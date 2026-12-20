import { signal, untracked, View, Text, windowSize, UrlScheme } from "nsh"
import { Input, Select, Switch } from "nsh/base"
import { t, tf, locale, setLocale } from "./i18n"
export { t, tf, locale, setLocale }

export type Data = Record<string, any>
export const page = signal("登录"),
  tick = signal(0),
  busy = signal(false),
  busyLabel = signal("正在处理…"),
  dirty = signal(false)
export type ToastKind = "info" | "success" | "error"
export interface ToastItem {
  id: number
  text: string
  kind: ToastKind
}
export const notice = signal(""),
  alert = signal(false),
  toasts = signal<ToastItem[]>([]),
  modal = signal<any>(null)
let toastSeq = 0
export function dismissToast(id: number) {
  toasts.update((list) => list.filter((item) => item.id !== id))
}
export const model: Data = {
  raw: {},
  defaults: {},
  state: {},
  history: [],
  cache: {},
  logs: [],
  job: null,
  diagnostics: {},
  system: {},
  authenticated: false,
  token: "",
  index: 0,
  settingsTab: "web",
  schedulerTab: "seed",
  callbackClient: "qbittorrent",
  callbackOrigin: "",
}
export const small = () => windowSize().width < 760
export const refresh = () => tick.update((n) => n + 1)

const ROUTE_PAGES: [string, string][] = [
  ["运行概览", "overview"],
  ["辅种任务", "tasks"],
  ["辅种修复", "repair"],
  ["执行记录", "history"],
  ["下载器", "downloaders"],
  ["辅种策略", "policy"],
  ["自动巡检", "scheduler"],
  ["消息通知", "notify"],
  ["缓存管理", "cache"],
  ["运行日志", "logs"],
  ["系统设置", "settings"],
  ["首次设置", "setup"],
]
const PAGE_TO_SLUG = new Map(ROUTE_PAGES)
const SLUG_TO_PAGE = new Map(ROUTE_PAGES.map(([name, slug]) => [slug, name]))
const SCHEDULER_TABS = new Set(["seed", "repair", "callback"])
const SETTINGS_TABS = new Set(["web", "account", "more"])

export function buildHash(name = page()): string {
  const slug = PAGE_TO_SLUG.get(name)
  if (!slug) return ""
  if (name === "自动巡检") {
    const tab = SCHEDULER_TABS.has(model.schedulerTab) ? model.schedulerTab : "seed"
    return `#/${slug}/${tab}`
  }
  if (name === "系统设置") {
    const tab = SETTINGS_TABS.has(model.settingsTab) ? model.settingsTab : "web"
    return `#/${slug}/${tab}`
  }
  return `#/${slug}`
}
export function parseHash(raw?: string): { page: string; tab?: string } | null {
  const source = raw ?? UrlScheme.url() ?? ""
  const idx = source.indexOf("#")
  const hash = idx >= 0 ? source.slice(idx) : source.startsWith("#") ? source : ""
  const h = hash.replace(/^#\/?/, "").trim()
  if (!h) return null
  const [slug, tab] = h.split("/")
  const target = SLUG_TO_PAGE.get(slug.toLowerCase())
  if (!target) return null
  if (target === "自动巡检") {
    return { page: target, tab: tab && SCHEDULER_TABS.has(tab) ? tab : "seed" }
  }
  if (target === "系统设置") {
    return { page: target, tab: tab && SETTINGS_TABS.has(tab) ? tab : "web" }
  }
  return { page: target }
}
export function syncHash(replace = false) {
  const next = buildHash()
  if (!next) return
  const current = UrlScheme.url()
  if (current) {
    const idx = current.indexOf("#")
    const curHash = idx >= 0 ? current.slice(idx) : ""
    if (curHash === next) return
  }
  try {
    UrlScheme.setUrl(next, { history: replace ? "replace" : "push" })
  } catch {}
}
export const muted = "text-sm text-slate-500 dark:text-slate-400"
export const ink = "text-slate-900 dark:text-slate-100"
export const panel =
  "rounded-2xl border border-slate-200 bg-white dark:bg-slate-900 dark:border-slate-700 p-5 gap-4"
export const row = "flex-row items-center flex-wrap gap-2"
export const input =
  "h-11 px-3 rounded-lg border border-slate-300 dark:border-slate-600 bg-white dark:bg-slate-800 text-base " +
  ink +
  " focus:border-teal-600"
export const date = (ms: number) => (ms ? new Date(ms).toLocaleString() : "—")
export const size = (n: number) =>
  n > 1048576 ? (n / 1048576).toFixed(1) + " MiB" : (n / 1024).toFixed(1) + " KiB"
export const copy = (x: any) => JSON.parse(JSON.stringify(x))
export function say(text: string, bad = false, kind?: ToastKind) {
  alert.set(bad)
  const msg = text ? t(text) : ""
  notice.set(msg)
  if (!msg) return
  const level: ToastKind = kind ?? (bad ? "error" : "success")
  const id = ++toastSeq
  toasts.update((list) => [...list.slice(-3), { id, text: msg, kind: level }])
  setTimeout(() => dismissToast(id), level === "error" ? 6500 : 4500)
}
export async function act(
  fn: () => any,
  label = "正在处理…",
  onError?: (message: string) => void,
) {
  if (busy()) return
  ;(globalThis as any).document?.activeElement?.blur?.()
  busyLabel.set(label)
  busy.set(true)
  say("")
  try {
    await fn()
  } catch (e) {
    const msg = e instanceof Error ? e.message : String(e)
    say(msg, true)
    if (onError) onError(msg)
  } finally {
    busy.set(false)
    busyLabel.set("正在处理…")
  }
}
export async function api(path: string, body?: any, method?: string) {
  const token = model.token
  const r = await fetch("/api/v1/" + path, {
    method: method || (body ? "POST" : "GET"),
    credentials: "same-origin",
    headers: {
      ...(token && path !== "login" && path !== "session"
        ? { Authorization: "Bearer " + token }
        : {}),
      "Content-Type": "application/json",
    },
    body: body ? JSON.stringify(body) : undefined,
    signal: AbortSignal.timeout(120000),
  })
  const reader = (r as any).body?.getReader()
  if (!reader) throw Error("无法读取管理服务响应")
  const decoder = new TextDecoder()
  let text = "",
    total = 0
  while (true) {
    const { done, value } = await reader.read()
    if (done) break
    total += value.byteLength
    if (total > 64 * 1024 * 1024) {
      await reader.cancel()
      throw Error("结果超过 64 MiB，请按下载器或 Tracker 缩小范围")
    }
    text += decoder.decode(value, { stream: true })
  }
  const result = JSON.parse(text + decoder.decode())
  if (
    r.status === 401 &&
    path !== "login" &&
    path !== "session" &&
    model.authenticated &&
    token === model.token
  ) {
    model.logout()
    say("登录已失效，请重新登录", true)
  }
  if (!r.ok) throw Error(result.error || "请求失败 " + r.status)
  return result
}
export function ask(title: string, detail: string, fn: () => any, label = "确认") {
  modal.set({ title: t(title), detail: t(detail), fn, label: t(label) })
}
export function button(title: string, fn: () => any, style = "plain", disabled = false) {
  const label = t(title)
  const bg = disabled
    ? style === "primary"
      ? "bg-teal-700/50 cursor-not-allowed opacity-60"
      : style === "danger"
        ? "bg-rose-700/50 cursor-not-allowed opacity-60"
        : "bg-slate-100 dark:bg-slate-800 cursor-not-allowed opacity-60"
    : style === "primary"
      ? "bg-teal-700 hover:bg-teal-800 active:opacity-70 cursor-pointer"
      : style === "danger"
        ? "bg-rose-700 hover:bg-rose-800 active:opacity-70 cursor-pointer"
        : "bg-slate-100 hover:bg-slate-200 dark:bg-slate-800 dark:hover:bg-slate-700 active:opacity-70 cursor-pointer"
  return (
    <View
      role="button"
      accessibilityLabel={label}
      accessibilityState={{ disabled }}
      class={"rounded-lg justify-center px-4 py-2.5 " + bg}
      onPress={() => {
        if (!disabled && !busy()) fn()
      }}
    >
      <Text class={"text-sm font-semibold " + (style === "plain" ? ink : "text-white")}>
        {label}
      </Text>
    </View>
  )
}
export function heading(title: string, hint = "") {
  return (
    <View class="gap-1">
      <Text class={"font-semibold text-lg " + ink}>{t(title)}</Text>
      {hint ? <Text class={muted}>{t(hint)}</Text> : null}
    </View>
  )
}
export function choice(
  value: string,
  options: string[],
  onChange: (v: string) => void,
  labels: Data = {},
) {
  return (
    <Select
      class="min-w-[145px]"
      items={options.map((v) => ({ value: v, title: t(labels[v] || v) }))}
      value={value}
      onChange={(e) => {
        if (e.value !== null) onChange(e.value)
      }}
      popupClass="border border-slate-200 rounded-xl bg-white dark:bg-slate-800 dark:border-slate-600 shadow-lg"
      listClass="p-1 max-h-[300px]"
      itemClass={
        "p-3 rounded-lg cursor-pointer focus:bg-teal-100 selected:bg-teal-600 selected:text-white " +
        ink
      }
      trigger={
        <View class={input + " flex-row items-center justify-between gap-2 cursor-pointer"}>
          <Text class={ink}>{t(labels[value] || value || "请选择")}</Text>
          <Text class={muted}>⌄</Text>
        </View>
      }
    />
  )
}
export function toggle(value: boolean, fn: (v: boolean) => void, label: string) {
  return (
    <Switch
      accessibilityLabel={t(label)}
      checked={value}
      onChange={(e) => fn(e.checked)}
      trackClass="w-11 h-6 p-0.5 rounded-full cursor-pointer bg-slate-300 checked:bg-teal-600"
      thumbClass="w-5 h-5 bg-white rounded-full checked:translate-x-5"
    />
  )
}
export function get(path: string, from: any = model.raw): any {
  return path.split(".").reduce((o, k) => o?.[k], from)
}
export function put(path: string, value: any, draw = true) {
  const keys = path.split("."),
    last = keys.pop()!
  let obj = model.raw
  for (const key of keys) obj = obj[key] ??= {}
  if (value === undefined) delete obj[last]
  else obj[last] = value
  dirty.set(true)
  model.diagnostics = {}
  if (draw) refresh()
}
export function render(fn: () => any) {
  tick()
  locale()
  return untracked(fn)
}
export function clients(): Data[] {
  return Array.isArray(model.raw.clients)
    ? model.raw.clients.filter((x: any) => x && typeof x === "object")
    : []
}
export function payload() {
  return { revision: model.cfg.revision, raw: model.raw }
}
export function configure(c: Data) {
  model.cfg = c
  model.raw = copy(c.raw)
  model.defaults = c.defaults
  dirty.set(false)
  refresh()
}
export function changes(base: any, current: any, path = ""): string[] {
  if (JSON.stringify(base) === JSON.stringify(current)) return []
  if (/password|auth_key|headers|proxy|webhook|mirror|chat_id|token|private_key/.test(path))
    return [path + " · 凭据已修改"]
  if ((base && typeof base === "object") || (current && typeof current === "object")) {
    return [...new Set([...Object.keys(base || {}), ...Object.keys(current || {})])].flatMap((k) =>
      changes(base?.[k], current?.[k], path ? path + "." + k : k),
    )
  }
  const display = (x: any) =>
    String(x ?? "默认").includes("\u0024{") ? "环境变量" : String(x ?? "默认")
  return [path + "   " + display(base) + " → " + display(current)]
}
export function save(next?: () => void) {
  act(async () => {
    const draft = copy(payload())
    const check = await api("config/validate", draft)
    const diff = changes(model.cfg.raw, draft.raw)
    ask(
      "确认保存配置",
      [
        t(
          check.scheduled
            ? "自动巡检已开启。运行中的守护进程重载后可能立即执行。"
            : "自动巡检已关闭。",
        ),
        check.takeover ? t("已允许异号接管，请确认有权管理这些任务。") : "",
        ...diff.slice(0, 20),
        diff.length > 20 ? tf("另有 {0} 项修改", diff.length - 20) : "",
      ]
        .filter(Boolean)
        .join("\n"),
      async () => {
        configure(await api("config", { ...draft, confirm: true }, "PATCH"))
        try {
          model.state = await api("status")
        } catch {}
        refresh()
        say("配置已保存")
        if (next) setTimeout(next, 0)
      },
      "保存配置",
    )
  })
}
export function diagnostics(
  id = "",
  onSuccess?: (rows: Data[], report: Data) => void,
  onError?: (message: string) => void,
  clientsOnly = false,
) {
  act(
    async () => {
      const r = await api("config/check", { ...payload(), client: id, clientsOnly })
      const rows = r.clients as Data[]
      for (const c of rows) model.diagnostics[c.client] = c
      const summary = rows
        .map((c) => c.client + " 共 " + c.tasks + " 项，抽检 " + c.sampled + " 项")
        .join(" / ")
      say(
        clientsOnly || !r.user_id
          ? "下载器检查通过 · " + summary
          : "用户 " + r.user_id + " 验证通过 · " + summary,
      )
      if (onSuccess) onSuccess(rows, r)
      refresh()
    },
    "正在测试连接…",
    onError,
  )
}
