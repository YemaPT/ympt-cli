use anyhow::{Context, Result, bail, ensure};
use std::{collections::BTreeMap, str::from_utf8};
pub(crate) struct Node<'a> {
    pub(crate) raw: &'a [u8],
    data: Data<'a>,
}
enum Data<'a> {
    Int(i64),
    Bytes(&'a [u8]),
    List(Vec<Node<'a>>),
    Dict(BTreeMap<&'a [u8], Node<'a>>),
}
impl<'a> Node<'a> {
    pub(crate) fn dict(&self) -> Result<&BTreeMap<&'a [u8], Node<'a>>> {
        if let Data::Dict(d) = &self.data {
            Ok(d)
        } else {
            bail!("预期字典")
        }
    }
    pub(crate) fn field(&self, key: &str) -> Result<&Node<'a>> {
        self.dict()?
            .get(key.as_bytes())
            .with_context(|| format!("缺少 {key}"))
    }
    pub(crate) fn list(&self) -> Result<&[Node<'a>]> {
        if let Data::List(l) = &self.data {
            Ok(l)
        } else {
            bail!("预期列表")
        }
    }
    pub(crate) fn bytes(&self) -> Result<&'a [u8]> {
        if let Data::Bytes(b) = self.data {
            Ok(b)
        } else {
            bail!("预期字节串")
        }
    }
    pub(crate) fn number(&self) -> Result<u64> {
        if let Data::Int(n) = self.data {
            Ok(n.try_into()?)
        } else {
            bail!("预期整数")
        }
    }
    pub(crate) fn part(&self) -> Result<&'a str> {
        let s = from_utf8(self.bytes()?)?;
        ensure!(safe_part(s), "不安全的种子路径");
        Ok(s)
    }
}
fn safe_part(s: &str) -> bool {
    !s.is_empty()
        && !matches!(s, "." | "..")
        && !s.contains(['/', '\\', ':'])
        && !s.chars().any(char::is_control)
}
pub fn safe_path(s: &str) -> bool {
    s.split('/').all(safe_part)
}
fn take<'a>(input: &mut &'a [u8], n: usize) -> Result<&'a [u8]> {
    let (first, rest) = input.split_at_checked(n).context("种子截断")?;
    *input = rest;
    Ok(first)
}
pub(crate) fn parse<'a>(input: &mut &'a [u8], depth: u8, budget: &mut usize) -> Result<Node<'a>> {
    ensure!(depth <= 64 && *budget > 0, "种子结构过大");
    *budget -= 1;
    let start = *input;
    let data = match start.first().context("种子为空")? {
        b'i' => {
            take(input, 1)?;
            let end = input
                .iter()
                .position(|&b| b == b'e')
                .context("整数未结束")?;
            let text = from_utf8(take(input, end)?)?;
            let n = text.parse::<i64>()?;
            ensure!(n.to_string() == text, "非法整数");
            take(input, 1)?;
            Data::Int(n)
        }
        b'l' | b'd' => {
            let dict = take(input, 1)? == b"d";
            let mut map = BTreeMap::new();
            let mut list = Vec::new();
            while input.first() != Some(&b'e') {
                let item = parse(input, depth + 1, budget)?;
                if dict {
                    ensure!(
                        map.insert(item.bytes()?, parse(input, depth + 1, budget)?)
                            .is_none(),
                        "重复的字典键"
                    )
                } else {
                    list.push(item)
                }
            }
            take(input, 1)?;
            if dict {
                Data::Dict(map)
            } else {
                Data::List(list)
            }
        }
        b'0'..=b'9' => {
            let n = input.iter().position(|&b| b == b':').context("缺少长度")?;
            let text = from_utf8(take(input, n)?)?;
            let size = text.parse::<usize>()?;
            ensure!(size.to_string() == text, "非法长度");
            take(input, 1)?;
            Data::Bytes(take(input, size)?)
        }
        _ => bail!("无效 Bencode，可能是站点错误页"),
    };
    Ok(Node {
        raw: &start[..start.len() - input.len()],
        data,
    })
}
