import logo from "./logo.png"
import {
  Text,
  View,
  Image,
  Scroll,
  mount,
  signal,
  colorScheme,
  setColorScheme,
  windowSize,
} from "nsh"
import { Input, Dialog } from "nsh/base"
import {
  model as m,
  api,
  act,
  alert,
  ask,
  dirty,
  busy,
  button,
  configure,
  heading,
  input,
  ink,
  modal,
  muted,
  notice,
  page,
  panel,
  refresh,
  render,
  row,
  save,
  say,
  small,
} from "./core"
import { content, poll, run, update, resetFilters } from "./tasks"

const sections = [
  ["工作台", "运行概览", "辅种任务", "辅种修复", "执行记录"],
  ["配置", "下载器", "辅种策略", "自动巡检", "消息通知"],
  ["系统", "缓存管理", "运行日志", "系统设置"],
]
const menu = signal(false)
m.preview = () => run("preview")
async function load(first = false) {
  const cfg = await api("config")
  configure(cfg)
  m.state = await api("status")
  m.job = (await api("jobs")).job
  if (!cfg.warning)
    try {
      await update()
    } catch {
      say("数据库暂时不可用，请检查缓存设置", true)
    }
  if (first) {
    page.set(cfg.broken ? "系统设置" : cfg.new ? "首次设置" : "运行概览")
    void listen(++generation)
  }
  refresh()
}
function login() {
  let value = ""
  function submit() {
    act(async () => {
      m.token = value.trim()
      await load(true)
    })
  }
  return (
    <View class="flex-1 items-center justify-center px-5 bg-slate-100 dark:bg-slate-950">
      <View class={panel + " w-full max-w-[430px] p-7 gap-5"}>
        <View class={row}>
          <Image src={logo} class="w-12 h-12" />
          <Text class={"text-xl font-bold " + ink}>YMPT</Text>
        </View>
        {heading(
          "登录管理台",
          "输入 YMPT_WEB_TOKEN，或读取主目录中的 web.token 文件。令牌仅在当前页面内存中保留。",
        )}
        <Input
          class={input}
          masked
          placeholder="管理令牌"
          accessibilityLabel="管理令牌"
          autoComplete="off"
          onChange={(e) => (value = e.value)}
          onSubmit={submit}
        />
        {button("登录", submit, "primary")}
        {feedback()}
      </View>
    </View>
  )
}
function feedback() {
  return (
    <View>
      {busy() ? (
        <Text class={muted}>正在处理…</Text>
      ) : notice() ? (
        <Text class={alert() ? "text-rose-600" : "text-teal-600"}>{notice()}</Text>
      ) : null}
    </View>
  )
}
function go(to: string) {
  menu.set(false)
  say("")
  page.set(to)
  act(async () => {
    if (m.cfg.broken) return
    if (to === "运行日志") m.logs = (await api("logs")).lines
    if (["运行概览", "执行记录", "缓存管理", "自动巡检"].includes(to)) await update()
    refresh()
  })
}
function navigation() {
  return (
    <Scroll class={small() ? "flex-1 bg-slate-900" : "w-[208px] bg-slate-900"}>
      <View class="px-4 pt-6 pb-8 gap-2">
        <View class="flex-row gap-3 items-center px-3 mb-4">
          <Image src={logo} class="w-10 h-10" />
          <Text class="text-white text-xl font-bold">YMPT</Text>
        </View>
        {sections.map(([group, ...items]) => (
          <View class="gap-1 mb-3">
            <Text class="text-slate-400 px-3 text-xs mb-1">{group}</Text>
            {items.map((n) => (
              <View
                role="button"
                onPress={() => go(n)}
                class={
                  "px-3 py-2 rounded-lg " + (page() === n ? "bg-teal-700" : "hover:bg-slate-800")
                }
              >
                <Text class={page() === n ? "text-white font-semibold" : "text-slate-200"}>
                  {n}
                </Text>
              </View>
            ))}
          </View>
        ))}
        <View role="button" class="p-3" onPress={() => go("首次设置")}>
          <Text class="text-teal-300">设置向导 ↗</Text>
        </View>
        <Text class="px-3 text-xs text-slate-400">v{m.state.version} · Native Shell</Text>
      </View>
    </Scroll>
  )
}
function reload() {
  const fn = async () => {
    await load()
    say("已重新加载")
  }
  if (dirty()) ask("放弃未保存修改", "重新载入磁盘配置，当前修改会丢失。", fn, "重新加载")
  else act(fn)
}
function workspace() {
  return (
    <View class="flex-1 bg-slate-50 dark:bg-slate-950">
      <View class="border-b border-slate-200 dark:border-slate-800 px-4 py-3 gap-1 bg-white dark:bg-slate-900">
        <View class={row}>
          {small() ? button("☰", () => menu.set(true)) : null}
          <Text class={"font-bold flex-1 text-lg " + ink}>{page()}</Text>
          {button(colorScheme() === "dark" ? "浅色" : "深色", () =>
            setColorScheme(colorScheme() === "dark" ? "light" : "dark"),
          )}
          {button("刷新", reload)}
          {button("退出", () =>
            ask("退出登录", "清除页面中的令牌和未保存的修改。", () => {
              generation++
              resetFilters()
              m.token = ""
              m.raw = {}
              m.cfg = null
              m.job = null
              m.step = 0
              m.diagnostics = {}
              m.logs = []
              dirty.set(false)
              page.set("登录")
            }),
          )}
        </View>
        {feedback()}
        {dirty() ? (
          <View class={row}>
            <Text class={"flex-1 " + muted}>有未保存的修改</Text>
            {button("放弃", reload)}
            {button("检查并保存", () => save(), "primary")}
          </View>
        ) : null}
      </View>
      {page() && (
        <Scroll class="flex-1">
          <View
            class={
              small()
                ? "gap-4 px-4 pt-5 pb-16"
                : "w-full max-w-[1060px] self-center gap-5 px-9 pt-7 pb-16"
            }
          >
            {render(() =>
              m.cfg.warning ? <Text class="text-rose-600">{m.cfg.warning}</Text> : null,
            )}
            {render(() =>
              m.cfg.overrides.length ? (
                <Text class={muted}>环境变量优先于文件 · {m.cfg.overrides.join(", ")}</Text>
              ) : null,
            )}
            {render(() =>
              m.state.daemon === "pending" ? (
                <Text class="text-amber-600">新配置尚未通过在线检查，正在使用上次有效配置。</Text>
              ) : null,
            )}
            {render(() => content(page()))}
          </View>
        </Scroll>
      )}
    </View>
  )
}
function confirmDialog(d: any) {
  return (
    <Dialog animation="none" accessibilityLabel={d.title}>
      <View class="flex-1 justify-center items-center bg-black/50 p-5">
        <View class={panel + " max-w-[540px] w-full"}>
          {heading(d.title)}
          <Scroll style={{ maxHeight: Math.min(windowSize().height * 0.45, 420) }}>
            <Text class={ink}>{d.detail}</Text>
          </Scroll>
          <View class={row}>
            {button("取消", () => modal.set(null))}
            {button(
              d.label,
              () => {
                modal.set(null)
                act(d.fn)
              },
              d.label === "确认执行" ? "danger" : "primary",
            )}
          </View>
        </View>
      </View>
    </Dialog>
  )
}
// Events carry invalidations only. Requests still require the bearer token.
let generation = 0
async function listen(id: number) {
  try {
    while (id === generation) {
      const response = await fetch("/api/v1/events", {
        signal: AbortSignal.timeout(300000),
        headers: { Authorization: "Bearer " + m.token },
      })
      const reader = (response as any).body?.getReader()
      if (!reader || !response.ok) return
      while (id === generation) {
        const { done, value } = await reader.read()
        if (done) break
        if (String.fromCharCode(...value).includes("changed")) void watch()
      }
      await reader.cancel()
      await new Promise((resolve) => setTimeout(() => resolve(true), 500))
    }
  } catch {
    /* A proxy may not stream. Periodic polling remains available. */
  }
}
let polling = false
async function watch() {
  if (polling || busy() || page() === "登录") return
  polling = true
  try {
    if (m.job?.state === "running") {
      await poll()
      return
    } else if (!m.cfg.broken && page() === "运行日志") {
      const rows = (await api("logs")).lines
      if (JSON.stringify(rows) !== JSON.stringify(m.logs)) {
        m.logs = rows
        refresh()
      }
    } else if (page() !== "登录") {
      const state = await api("status")
      if (state.daemon !== m.state.daemon || Math.abs(state.next - m.state.next) > 500) {
        await update()
        refresh()
      }
    }
  } catch {
    say("连接中断，请刷新重试", true)
  } finally {
    polling = false
  }
}
function App() {
  setInterval(watch, 2500)
  return (
    <View class="flex-1">
      {page() === "登录" ? (
        login()
      ) : (
        <View class="flex-1 flex-row">
          {!small() || menu() ? navigation() : null}
          {!small() || !menu() ? workspace() : null}
        </View>
      )}
      {modal() ? confirmDialog(modal()) : null}
    </View>
  )
}
mount(App)
