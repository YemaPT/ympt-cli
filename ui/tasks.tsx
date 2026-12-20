import { View, Text, signal, Clipboard } from "nsh"
import { Input } from "nsh/base"
import {
  model as m,
  page,
  Data,
  dirty,
  clients,
  button,
  choice,
  date,
  size,
  muted,
  ink,
  input,
  panel,
  row,
  heading,
  refresh,
  ask,
  act,
  api,
  say,
  diagnostics,
  syncHash,
  t,
  tf,
} from "./core"
import { settings } from "./settings"

export const states: Data = {
  off: "独立管理",
  active: "配置已加载",
  waiting: "待机 · 等待验证",
  reloading: "正在加载新配置",
  pending: "新配置未生效",
}
const names: Data = {
  preview: "辅种预演",
  check: "只读盘点",
  repair: "修复预演",
  execute: "执行结果",
  links: "硬链接盘点",
  "cross-seed": "跨站辅种",
  takeover: "异号接管",
  incomplete: "未完成",
  unindexed: "未收录",
  protected: "已保护",
  seeding: "做种中",
  failed: "失败",
  recheck_requested: "已请求校验",
  taken_over: "已接管",
  added: "已添加",
  pending: "布局待核对",
  mismatch: "布局不同",
  matched: "布局匹配",
  no_source: "无原种",
  multiple_sources: "多个原种",
  limited: "超过上限",
}
const nameOf = (s: string) => t(names[s] || s)
const selected = new Set<number>()
const search = signal(""),
  filter = signal("全部状态"),
  offset = signal(0)
let client = "全部下载器",
  tracker = ""
export function resetFilters() {
  client = "全部下载器"
  tracker = ""
  offset.set(0)
  search.set("")
  filter.set("全部状态")
  selected.clear()
}
const isRepair = () => page() === "辅种修复"
export async function update() {
  const status = await api("status"),
    history = await api("history"),
    cache = await api("cache")
  m.state = status
  m.history = history.history
  m.cache = cache
}
export function run(kind: string) {
  return act(() => submit(kind))
}
async function submit(kind: string, more: Data = {}) {
  if (dirty()) {
    say("请先保存或放弃配置修改，再发起任务", true)
    return
  }
  if (!more.preview && page() !== "辅种任务" && page() !== "辅种修复") resetFilters()
  m.job = await api("jobs", {
    kind,
    client: client === "全部下载器" ? "" : client,
    tracker,
    ...more,
  })
  selected.clear()
  offset.set(0)
  search.set("")
  filter.set("全部状态")
  if (kind !== "links")
    page.set(kind === "repair" || more.operation === "repair" ? "辅种修复" : "辅种任务")
    syncHash()
  refresh()
}
export async function poll() {
  const r = await api("jobs")
  if (m.job?.id !== r.job?.id) selected.clear()
  m.job = r.job
  if (m.job?.state !== "running") await update()
  refresh()
}
function confirmSelection() {
  const job = m.job
  const indices = [...selected]
  const items = indices.map((i) => job.result.items[i])
  const first = items[0]
  if (!first) return
  if (items.some((i) => i.client !== first.client || i.status !== first.status)) {
    say("请按下载器和操作类型分别选择", true)
    return
  }
  const operation = first.status
  const impact =
    operation === "repair"
      ? "将移除未完成的本站任务，保留数据并请求校验外站原种。校验完成后需重新辅种。"
      : operation === "takeover"
        ? "将变更原任务归属，替换模式可能移除原任务。请核实账号和所有权。"
        : "将添加新的辅种任务并保留原任务。布局将在执行时重新核对。"
  ask(
    nameOf(operation) + " · " + first.client + " · " + indices.length + " 项",
    "当前账号 " +
      first.account_id +
      " · " +
      size(items.reduce((n, t) => n + (t.size || 0), 0)) +
      "\n" +
      impact +
      "\n" +
      items
        .slice(0, 12)
        .map((i) => i.name)
        .join("\n"),
    () => submit("execute", { preview: job.id, operation, indices, confirm: true }),
    "确认执行",
  )
}
function paging(n: number) {
  return (
    <View class={row}>
      {offset() > 0 ? button("上一页", () => offset.update((v) => Math.max(0, v - 20))) : null}
      <Text class={muted}>
        共 {n} 项 · 第 {Math.floor(offset() / 20) + 1} 页
      </Text>
      {offset() + 20 < n ? button("下一页", () => offset.update((v) => v + 20)) : null}
    </View>
  )
}
function resultRows(job: Data) {
  const list: Data[] = job.result.items
  const writable = ["preview", "repair"].includes(job.kind)
  const statuses = [...new Set<string>(list.map((t) => t.status))]
  const rows = () =>
    list
      .map((t, i) => ({ t, i }))
      .filter(({ t }) => {
        const s = filter()
        return (
          (s === "全部状态" ||
            s === t.status ||
            (s === "可操作" && t.actionable) ||
            (s === "失败" && t.result === "failed") ||
            (s === "布局不同" && t.layout === "mismatch")) &&
          (client === "全部下载器" || t.client === client) &&
          [t.name, t.client, t.info_hash].join(" ").toLowerCase().includes(search().toLowerCase())
        )
      })
  const visible = () => rows().slice(offset(), offset() + 20)
  function choose(i: number) {
    if (selected.has(i)) selected.delete(i)
    else selected.add(i)
    refresh()
  }
  return (
    <View class="gap-3">
      <Input
        class={input}
        placeholder="搜索名称、哈希或下载器"
        defaultValue={search()}
        onChange={(e) => {
          offset.set(0)
          search.set(e.value)
        }}
      />
      <View class={row}>
        {choice(
          filter(),
          ["全部状态", "可操作", "失败", "布局不同", ...statuses],
          (v) => {
            filter.set(v)
            offset.set(0)
            refresh()
          },
          names,
        )}
        {writable
          ? button("选中本页", () => {
              for (const { t, i } of visible()) if (t.actionable) selected.add(i)
              refresh()
            })
          : null}
        {selected.size
          ? button("清空", () => {
              selected.clear()
              refresh()
            })
          : null}
        {selected.size
          ? button("确认所选 " + selected.size + " 项", confirmSelection, "primary")
          : null}
      </View>
      {paging(rows().length)}
      {visible().map(({ t, i }) => (
        <View class="border-t border-slate-200 dark:border-slate-700 py-3 gap-1">
          <View class={row}>
            {writable && t.actionable
              ? button(
                  selected.has(i) ? "已选" : "选择",
                  () => choose(i),
                  selected.has(i) ? "primary" : "plain",
                )
              : null}
            <Text class={"flex-1 font-medium " + ink}>{t.name}</Text>
            <Text
              class={
                t.result === "failed" || t.status === "failed" ? "text-rose-600" : "text-teal-600"
              }
            >
              {nameOf(t.result || t.status)}
            </Text>
          </View>
          <Text class={muted}>
            {[
              t.client,
              t.info_hash?.slice(0, 12),
              size(t.size || 0),
              t.torrent_id ? "#" + t.torrent_id : "",
              t.uid ? "UID " + t.uid : "",
              nameOf(t.layout),
              t.policy,
              t.source_trackers?.join(", "),
              t.progress_percent != null ? t.progress_percent + "%" : "",
            ]
              .filter(Boolean)
              .join("  ·  ")}
          </Text>
          {t.result === "failed" || t.status === "failed" ? (
            <Text class={muted}>
              {t.reason || "操作未完成，请检查服务端日志和下载器最新状态。"}
            </Text>
          ) : null}
        </View>
      ))}
    </View>
  )
}
export function metrics(data: Data) {
  return (
    <View class={row}>
      {Object.keys(data).map((k) => (
        <View class="flex-1 min-w-[125px] rounded-xl p-4 gap-2 bg-slate-100 dark:bg-slate-800">
          <Text class={muted}>{k}</Text>
          <Text class={"text-2xl font-semibold " + ink}>{data[k] ?? "—"}</Text>
        </View>
      ))}
    </View>
  )
}
function report() {
  const j = m.job
  if (!j) return null
  if (j.kind !== "links" && (j.kind === "repair" || j.operation === "repair") !== isRepair())
    return null
  const s = j.result?.summary
  return (
    <View class={panel}>
      {heading(nameOf(j.kind), date(j.started))}
      {j.state === "running" ? (
        <Text class="text-teal-600">
          {j.progress
            ? j.progress.stage + " · " + j.progress.done + " / " + j.progress.total
            : "已提交，等待执行"}{" "}
          · 可关闭浏览器
        </Text>
      ) : null}
      {j.error ? <Text class="text-rose-600">{j.error}</Text> : null}
      {s ? metrics({ 扫描: s.scanned, 新增: s.added, 接管: s.taken_over, 失败: s.failed }) : null}
      {j.result?.items ? resultRows(j) : null}
      {j.result?.candidates ? (
        <Text class={ink}>
          扫描 {j.result.scanned} 个目录 · 候选 {j.result.candidates.length} 个
          {"\n" + j.result.candidates.join("\n")}
        </Text>
      ) : null}
    </View>
  )
}
function tasks() {
  return (
    <View class="gap-4">
      <View class={panel}>
        {heading(
          isRepair() ? "修复未完成的本站任务" : "扫描下载器",
          isRepair()
            ? "仅处理存在唯一匹配原种的任务。"
            : "盘点与预演均不写入下载器。预演完成后可选择任务。",
        )}
        {choice(
          client,
          [
            "全部下载器",
            ...clients()
              .filter((c: Data) => c.enabled !== false)
              .map((c: Data) => c.id),
          ],
          (v) => {
            client = v
            offset.set(0)
            selected.clear()
            refresh()
          },
        )}
        <Input
          class={input}
          placeholder="按 Tracker 筛选 · 可选"
          defaultValue={tracker}
          onChange={(e) => (tracker = e.value)}
        />
        <View class={row}>
          {!isRepair() ? button("只读盘点", () => run("check")) : null}
          {button(
            isRepair() ? "预演修复" : "开始预演",
            () => run(isRepair() ? "repair" : "preview"),
            "primary",
          )}
          {button("刷新进度", () => act(poll))}
        </View>
      </View>
      {report()}
    </View>
  )
}
function history(rows: Data[]) {
  return (
    <View class={panel}>
      {heading("执行记录", rows.length ? tf("最近 {0} 次运行", rows.length) : t("尚无运行记录"))}
      {rows.map((r) => (
        <View class="gap-1 border-t border-slate-200 dark:border-slate-700 pt-3">
          <Text class={"font-medium " + ink}>
            {date(r.started_at)} · {r.trigger}
          </Text>
          <Text class={muted}>
            {t("已扫描")} {r.scanned} · {t("已新增")} {r.added} · {t("已接管")} {r.taken_over} ·{" "}
            {t("失败")} {r.failed}
          </Text>
        </View>
      ))}
    </View>
  )
}
function trend() {
  const rows = m.history.slice(0, 20).reverse()
  const max = Math.max(1, ...rows.map((r: Data) => r.scanned))
  return (
    <View class={panel}>
      <Text class={muted}>{tf("最近 {0} 轮扫描量，从左到右 · 红色表示有失败项", rows.length)}</Text>
      <View class="flex-row gap-1 items-end">
        {rows.map((r: Data) => (
          <View
            accessibilityLabel={date(r.started_at) + " " + t("已扫描") + " " + r.scanned}
            style={{ height: Math.max(3, (r.scanned / max) * 56) }}
            class={"flex-1 rounded-sm " + (r.failed ? "bg-rose-500" : "bg-teal-600")}
          />
        ))}
      </View>
    </View>
  )
}
function dashboard() {
  const last = m.history[0] || {}
  const nextSeed = m.state.nextSeed ?? m.state.next ?? 0
  const nextRepair = m.state.nextRepair ?? 0
  return (
    <View class="gap-4">
      <View class="p-6 rounded-2xl gap-4 bg-teal-900">
        <Text class="text-teal-200 text-sm">YMPT / {t(states[m.state.daemon] || "")}</Text>
        <Text class="text-white text-2xl font-semibold">
          {nextSeed
            ? tf("下次辅种  {0}", date(nextSeed))
            : nextRepair
              ? tf("下次修复  {0}", date(nextRepair))
              : t("暂无计划中的巡检")}
        </Text>
        {nextSeed && nextRepair ? (
          <Text class="text-teal-200 text-sm">{tf("下次修复  {0}", date(nextRepair))}</Text>
        ) : null}
        <View class={row}>
          {button("开始预演", () => run("preview"))}
          {button("巡检设置", () => m.go("自动巡检"), "primary")}
        </View>
      </View>
      {heading("最近一次运行", date(last.started_at))}
      {m.history.length > 1 ? trend() : null}
      {metrics({
        [t("已扫描")]: last.scanned,
        [t("已新增")]: last.added,
        [t("已接管")]: last.taken_over,
        [t("失败")]: last.failed,
      })}
      <View class={panel}>
        {heading("下载器", "手动检查连接状态，避免定期唤醒下载器。")}
        {clients().map((c: Data, i: number) => (
          <View class={row}>
            <Text class={"flex-1 font-semibold " + ink}>{c.name || c.id}</Text>
            <Text class={muted}>
              {c.type} ·{" "}
              {c.enabled === false
                ? t("已停用")
                : m.diagnostics[c.id]
                  ? "在线 · " + m.diagnostics[c.id].tasks + " 项"
                  : t("未检查")}
            </Text>
            {button("编辑", () => {
              m.index = i
              m.go("下载器")
            })}
          </View>
        ))}
        <View class={row}>
          {button("检查连接", () => diagnostics())}
          {button(tf("缓存 {0}", size(m.cache.bytes || 0)), () => m.go("缓存管理"))}
        </View>
      </View>
      {history(m.history.slice(0, 5))}
    </View>
  )
}
function cache() {
  const stats = m.cache
  return (
    <View class="gap-4">
      <View class={panel}>
        {heading("缓存占用", size(stats.bytes || 0))}
        {metrics({ 索引命中: stats.hits, 未命中: stats.misses, 运行记录: stats.runs })}
        {Object.entries(stats)
          .filter(([k, v]) => typeof v === "object")
          .map(([k, v]: [string, any]) => (
            <Text class={ink}>
              {k} · {v.entries} 条，已过期 {v.expired} 条
            </Text>
          ))}
        <View class={row}>
          {["expired", "miss", "pt", "all"].map((scope, i) => {
            const label = ["清理过期和孤儿", "清理未命中", "清理站点索引", "清理全部缓存"][i]
            return button(label, () =>
              ask(
                label,
                "清理后需重新查询，运行历史保留。",
                async () => {
                  m.cache = await api("cache/clear", { scope, confirm: true })
                  refresh()
                  say("已完成清理")
                },
                "清理",
              ),
            )
          })}
        </View>
        {button("只读盘点硬链接目录", () => run("links"))}
      </View>
      {m.job?.kind === "links" ? report() : null}
      {settings("缓存管理")}
    </View>
  )
}
const logSearch = signal("")
let level = "全部级别",
  downloader = "全部下载器"
function logs() {
  const lines = () =>
    m.logs.filter(
      (l: Data) =>
        (level === "全部级别" || l.level === level) &&
        (downloader === "全部下载器" || l.client === downloader) &&
        JSON.stringify(l).includes(logSearch()),
    )
  return (
    <View class={panel}>
      {heading("运行日志", "自动刷新最近 7 个文件，最多 500 条。敏感诊断仅在主机可见。")}
      <View class={row}>
        {choice(level, ["全部级别", "error", "warn", "info", "debug", "trace"], (v) => {
          level = v
          refresh()
        })}
        {choice(downloader, ["全部下载器", ...clients().map((c: Data) => c.id)], (v) => {
          downloader = v
          refresh()
        })}
        {button("导出 JSON", () =>
          act(() => {
            const browser = globalThis as any
            if (!browser.document) throw Error("当前平台请使用复制")
            const link = browser.document.createElement("a")
            link.download = "ympt-logs.json"
            const blob = new browser.Blob([JSON.stringify(lines(), null, 2)], {
              type: "application/json",
            })
            link.href = browser.URL.createObjectURL(blob)
            link.click()
            setTimeout(() => browser.URL.revokeObjectURL(link.href), 2000)
          }),
        )}
        {button("复制脱敏日志", () =>
          act(async () => {
            const result = await Clipboard.writeText(JSON.stringify(lines(), null, 2))
            say(result === "failed" ? "无法访问剪贴板" : "已请求复制")
          }),
        )}
      </View>
      <Input
        class={input}
        defaultValue={logSearch()}
        placeholder={t("筛选日志")}
        onChange={(e) => logSearch.set(e.value)}
      />
      {lines().length ? (
        lines().map((l: Data) => (
          <View class="gap-1">
            <Text class={muted}>
              {l.time} · {l.level} {l.client}
            </Text>
            <Text class={ink}>{l.message}</Text>
          </View>
        ))
      ) : (
        <Text class={muted}>{t("暂无匹配记录")}</Text>
      )}
    </View>
  )
}
export function content(name: string) {
  if (name === "运行概览") return dashboard()
  if (name === "辅种任务" || name === "辅种修复") return tasks()
  if (name === "执行记录") return history(m.history)
  if (name === "缓存管理") return cache()
  if (name === "运行日志") return logs()
  return settings(name)
}
