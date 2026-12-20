use clap::{Args, Parser, Subcommand};
use std::path::PathBuf;

#[derive(Parser)]
#[command(version, about, disable_help_subcommand = true)]
pub struct Cli {
    #[arg(long, env = "YMPT_HOME", global = true)]
    pub home: Option<PathBuf>,
    #[arg(short, long, global = true)]
    pub config: Option<PathBuf>,
    #[arg(long, global = true, help = "输出机器可读的 JSON")]
    pub json: bool,
    #[arg(short, long, global = true)]
    pub quiet: bool,
    #[arg(short,long,global=true,action=clap::ArgAction::Count)]
    pub verbose: u8,
    #[arg(long,global=true,default_value="auto",value_parser=["auto","always","never"])]
    pub color: String,
    #[command(subcommand)]
    pub command: Command,
}
#[derive(Subcommand)]
pub enum Command {
    /// 生成当前版本的 Shell 补全脚本
    Completions { shell: clap_complete::Shell },
    /// 生成 roff 格式手册
    Man,
    /// 扫描、跨站辅种与账号切换
    Seed(SeedArgs),
    /// 启动浏览器管理界面，不运行自动巡检
    #[cfg(feature = "web")]
    Web {
        /// 监听地址，如 0.0.0.0:28732 或 127.0.0.1:28733
        #[arg(long, env = "YMPT_WEB_LISTEN", value_name = "ADDR")]
        listen: Option<std::net::SocketAddr>,
        /// 指定监听端口，覆盖监听地址中的端口
        #[arg(short = 'p', long)]
        port: Option<u16>,
        #[arg(long)]
        open: bool,
    },
    /// 按配置定期执行，默认同时开启 Web 管理台
    Daemon {
        /// 不启动 Web 管理台，仅运行自动巡检
        #[cfg(feature = "web")]
        #[arg(long, conflicts_with = "health")]
        no_web: bool,
        /// Web 管理台监听地址，如 0.0.0.0:28732 或 127.0.0.1:28733
        #[cfg(feature = "web")]
        #[arg(long, env = "YMPT_WEB_LISTEN", value_name = "ADDR")]
        listen: Option<std::net::SocketAddr>,
        /// 指定 Web 管理台监听端口，覆盖监听地址中的端口
        #[cfg(feature = "web")]
        #[arg(short = 'p', long, conflicts_with_all = ["no_web", "health"])]
        port: Option<u16>,
        #[arg(long, hide = true)]
        health: bool,
    },
    /// 查看生效配置和路径（默认脱敏）
    Config {
        #[arg(long)]
        reveal: bool,
        #[command(subcommand)]
        action: Option<ConfigCmd>,
    },
    /// 统计或清理三级缓存
    Cache {
        #[command(subcommand)]
        action: Option<CacheCmd>,
    },
    /// 检查或安装新版本
    Upgrade(UpgradeArgs),
}
#[derive(Subcommand)]
pub enum ConfigCmd {
    /// 交互初始化、生成模板或迁移 Python yema
    Init(Init),
    /// 校验配置并验证站点、下载器和文件访问
    Check {
        #[arg(long)]
        offline: bool,
        #[arg(long, value_delimiter = ',')]
        client: Vec<String>,
    },
}
#[derive(Args, Default)]
pub struct Init {
    #[arg(long, conflicts_with = "from_legacy")]
    pub template: bool,
    #[arg(long, requires = "template")]
    pub full: bool,
    #[arg(short, long)]
    pub output: Option<PathBuf>,
    #[arg(long,num_args=0..=1,default_missing_value="~/.yema")]
    pub from_legacy: Option<String>,
}
#[derive(Subcommand)]
pub enum CacheCmd {
    /// 按时间倒序查看最近的巡检和手动运行摘要
    History {
        #[arg(long,default_value_t=20,value_parser=clap::value_parser!(u16).range(1..=500))]
        limit: u16,
        #[arg(long)]
        failed: bool,
    },
    /// 只读列出所有启用下载器都未报告的硬链接候选目录
    Links,
    /// 默认清理过期与孤儿记录并整理数据库
    #[command(group(clap::ArgGroup::new("scope").args(["all","pt","pt_miss"])))]
    Clear {
        #[arg(long)]
        all: bool,
        #[arg(long)]
        pt: bool,
        #[arg(long)]
        pt_miss: bool,
    },
}
#[derive(Args)]
pub struct UpgradeArgs {
    #[arg(long)]
    pub check: bool,
    #[arg(long)]
    pub version: Option<String>,
    #[arg(
        long,
        conflicts_with = "version",
        help = "stable 或预览分支渠道，如 dev"
    )]
    pub channel: Option<String>,
    #[arg(long)]
    pub mirror: Option<String>,
    #[arg(short, long)]
    pub yes: bool,
    #[arg(long)]
    pub force: bool,
}
#[derive(Subcommand, Clone)]
pub enum SeedCmd {
    /// 移除未完成的本站任务并保留文件，触发外站原种校验
    ///
    /// 仅处理同一下载器中有唯一匹配外站原种的任务。提交校验后结束，不等待校验、不启动下载、不重新辅种。
    /// 可用 --dry-run 预演，--info-hash 指定本站任务，--tracker 筛选外站原种。
    Repair,
    /// 只读核查收录和归属，不下载目标种子
    Check,
}
#[derive(Args, Clone, Default)]
pub struct SeedArgs {
    #[command(subcommand)]
    pub action: Option<SeedCmd>,
    /// 筛选表格和 JSON 明细。检查和预演默认仅显示可操作项，执行后仅显示已操作和失败项。all 显示全部
    #[arg(long,global=true,value_parser=["all","actionable","cross-seed","takeover","seeding","unindexed","mismatch","incomplete","unsupported_v2"])]
    pub filter: Option<String>,
    #[arg(short = 'n', long, global = true)]
    pub dry_run: bool,
    #[arg(short, long, global = true)]
    pub yes: bool,
    #[arg(long,default_value="all",value_parser=["all","cross-seed","takeover"])]
    pub mode: String,
    #[arg(long, global = true)]
    pub limit: Option<usize>,
    #[arg(long, global = true, value_delimiter = ',')]
    pub client: Vec<String>,
    #[arg(long, global = true)]
    pub tracker: Option<String>,
    #[arg(long,global=true,value_delimiter=',',value_parser=parse_hash)]
    pub info_hash: Vec<String>,
    #[arg(long, global = true)]
    pub refresh: bool,
    #[arg(short,long,global=true,default_value="table",value_parser=["table","json"])]
    pub output: String,
    #[arg(long, global = true)]
    pub no_cache: bool,
    #[arg(long)]
    pub category: Option<String>,
    #[arg(long)]
    pub up_limit: Option<String>,
}
fn parse_hash(s: &str) -> Result<String, String> {
    if crate::domain::valid_hash(s) || crate::domain::v2_hash(s) {
        Ok(s.to_lowercase())
    } else {
        Err("info_hash 应为 40 或 64 位十六进制".into())
    }
}
impl SeedArgs {
    pub fn repairing(&self) -> bool {
        matches!(self.action, Some(SeedCmd::Repair))
    }
    pub fn preview(&self) -> bool {
        matches!(self.action, Some(SeedCmd::Check)) || self.dry_run
    }
    pub fn filter(&self) -> &str {
        self.filter.as_deref().unwrap_or(if self.preview() {
            "actionable"
        } else {
            "performed"
        })
    }
}

#[cfg(feature = "web")]
pub const WEB_LISTEN: &str = "0.0.0.0:28732";

#[cfg(feature = "web")]
pub fn web_listen(
    listen: Option<std::net::SocketAddr>,
    port: Option<u16>,
) -> anyhow::Result<std::net::SocketAddr> {
    let mut addr = match listen {
        Some(addr) => addr,
        None => WEB_LISTEN.parse()?,
    };
    if let Some(p) = port {
        addr.set_port(p);
    }
    Ok(addr)
}
