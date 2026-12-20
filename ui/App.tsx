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
  UrlScheme,
} from "nsh"
import { Input, Dialog } from "nsh/base"
import {
  model as m,
  api,
  act,
  ask,
  dirty,
  busy,
  busyLabel,
  button,
  configure,
  dismissToast,
  heading,
  input,
  ink,
  modal,
  muted,
  page,
  panel,
  parseHash,
  refresh,
  render,
  row,
  save,
  say,
  setLocale,
  small,
  syncHash,
  t,
  tf,
  toasts,
} from "./core"
import { content, poll, run, update, resetFilters } from "./tasks"

const sections = [
  ["工作台", "运行概览", "辅种任务", "辅种修复", "执行记录"],
  ["配置", "下载器", "辅种策略", "自动巡检", "消息通知"],
  ["系统", "缓存管理", "运行日志", "系统设置"],
]
const menu = signal(false),
  booting = signal(true)
m.preview = (kind = "preview") => run(kind)
async function restore() {
  try {
    const session = await api("session")
    setLocale(session.language)
    if (session.authenticated) {
      m.authenticated = true
      m.username = session.username
      m.defaultPassword = session.defaultPassword
      await load(true)
    }
  } catch {
    /* Fall back to login form if session check fails. */
  } finally {
    booting.set(false)
  }
}
async function load(first = false) {
  const cfg = await api("config")
  configure(cfg)
  m.system = await api("system")
  m.systemDraft = null
  setLocale(m.system.language)
  m.state = await api("status")
  m.job = (await api("jobs")).job
  if (!cfg.warning)
    try {
      await update()
    } catch {
      say("数据库暂时不可用，请检查缓存设置", true)
    }
  if (first) {
    if (cfg.broken) {
      m.settingsTab = "more"
      page.set("系统设置")
      syncHash(true)
    } else if (cfg.new) {
      page.set("首次设置")
      syncHash(true)
    } else {
      const parsed = parseHash()
      const target = parsed && parsed.page !== "首次设置" ? parsed.page : "运行概览"
      if (target === "自动巡检" && parsed?.tab) m.schedulerTab = parsed.tab
      if (target === "系统设置" && parsed?.tab) m.settingsTab = parsed.tab
      page.set(target)
      syncHash(true)
      if (target === "运行日志") {
        try {
          m.logs = (await api("logs")).lines
        } catch {}
      }
    }
    void listen(++generation)
  }
  refresh()
}
m.logout = () => {
  generation++
  resetFilters()
  m.authenticated = false
  m.token = ""
  m.raw = {}
  m.cfg = null
  m.job = null
  m.step = 0
  m.verifiedAccountSig = ""
  m.verifiedClientsSig = ""
  m.wizardStatus = {}
  m.diagnostics = {}
  m.logs = []
  dirty.set(false)
  page.set("登录")

  menu.set(false)
  modal.set(null)
  m.history = []
  m.state = {}
  m.cache = {}
  m.index = 0
}
function login() {
  let username = "",
    password = ""
  function submit() {
    act(async () => {
      const session = await api("login", { username, password })
      setLocale(session.language)
      m.authenticated = true
      m.token = session.token
      m.username = session.username
      m.defaultPassword = session.defaultPassword
      await load(true)
    }, "正在登录…")
  }
  return (
    <View class="flex-1 items-center justify-center px-5 bg-slate-100 dark:bg-slate-950">
      <View class={panel + " w-full max-w-[430px] p-7 gap-5 relative"}>
        <View
          style={busy() ? { pointerEvents: "none" } : undefined}
          class={"gap-5" + (busy() ? " opacity-55" : "")}
          accessibilityState={{ busy: busy(), disabled: busy() }}
        >
          <View class={row}>
            <Image src={logo} class="w-12 h-12" />
            <Text class={"text-xl font-bold " + ink}>YMPT</Text>
          </View>
          {heading("登录管理台", "使用此设备的管理账号登录。")}
          <Input
            class={input}
            placeholder={t("用户名")}
            accessibilityLabel={t("用户名")}
            onChange={(e) => (username = e.value)}
          />
          <Input
            class={input}
            masked
            placeholder={t("密码")}
            accessibilityLabel={t("密码")}
            autoComplete="off"
            onChange={(e) => (password = e.value)}
            onSubmit={submit}
          />
          {button("登录", submit, "primary")}
        </View>
        {busy() ? (
          <View
            style={{ position: "absolute", top: 0, right: 0, bottom: 0, left: 0, zIndex: 30 }}
            class="rounded-2xl bg-white/55 dark:bg-slate-900/55 items-center justify-center cursor-wait"
          >
            <View class="flex-row items-center gap-2.5 px-5 py-3 rounded-xl border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-900 shadow-lg">
              <View class="w-4 h-4 rounded-full border-2 border-teal-600 border-t-transparent animate-spin" />
              <Text class={"text-sm font-medium " + ink}>{t(busyLabel())}</Text>
            </View>
          </View>
        ) : null}
      </View>
    </View>
  )
}
function toastStack() {
  const list = toasts()
  if (!list.length) return null
  return (
    <View
      style={{
        position: "absolute",
        pointerEvents: "box-none",
        top: small() ? 12 : 20,
        right: small() ? 12 : 20,
        left: small() ? 12 : undefined,
        zIndex: 200,
      }}
      class="gap-2 items-end"
    >
      {list.map((item) => {
        const isErr = item.kind === "error"
        const isInfo = item.kind === "info"
        const border = isErr
          ? "border-rose-300 dark:border-rose-800"
          : isInfo
            ? "border-sky-300 dark:border-sky-800"
            : "border-teal-300 dark:border-teal-800"
        const badgeBg = isErr ? "bg-rose-600" : isInfo ? "bg-sky-600" : "bg-teal-600"
        const glyph = isErr ? "!" : isInfo ? "i" : "✓"
        return (
          <View
            role="alert"
            class={
              "flex-row items-center gap-3 px-4 py-3 rounded-xl border shadow-lg bg-white dark:bg-slate-900 max-w-[420px] " +
              border
            }
          >
            <View class={"w-5 h-5 rounded-full items-center justify-center " + badgeBg}>
              <Text class="text-white text-xs font-bold leading-none">{glyph}</Text>
            </View>
            <Text class={"text-sm flex-1 " + (isErr ? "text-rose-700 dark:text-rose-300" : ink)}>
              {item.text}
            </Text>
            <View
              role="button"
              accessibilityLabel={t("取消")}
              onPress={() => dismissToast(item.id)}
              class="px-1 cursor-pointer"
            >
              <Text class={muted}>×</Text>
            </View>
          </View>
        )
      })}
    </View>
  )
}
function go(to: string, fromHash = false) {
  menu.set(false)
  say("")
  page.set(to)
  if (!fromHash) syncHash(false)
  act(async () => {
    if (m.cfg.broken) return
    if (to === "运行日志") m.logs = (await api("logs")).lines
    if (["运行概览", "执行记录", "缓存管理", "自动巡检"].includes(to)) await update()
    refresh()
  })
}
m.go = (to: string) => go(to)
function applyHashRoute(url?: string) {
  if (!m.authenticated || page() === "登录" || !m.cfg) return
  const parsed = parseHash(url)
  if (!parsed) return
  if (m.cfg.broken && parsed.page !== "系统设置") {
    syncHash(true)
    return
  }
  if (parsed.page === "自动巡检" && parsed.tab) m.schedulerTab = parsed.tab
  if (parsed.page === "系统设置" && parsed.tab) m.settingsTab = parsed.tab
  if (page() === parsed.page) {
    refresh()
    return
  }
  go(parsed.page, true)
}
UrlScheme.on("change", (ev) => applyHashRoute(ev.url))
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
            <Text class="text-slate-400 px-3 text-xs mb-1">{t(group)}</Text>
            {items.map((n) => (
              <View
                role="button"
                onPress={() => go(n)}
                class={
                  "px-3 py-2 rounded-lg cursor-pointer " +
                  (page() === n ? "bg-teal-700" : "hover:bg-slate-800")
                }
              >
                <Text class={page() === n ? "text-white font-semibold" : "text-slate-200"}>
                  {t(n)}
                </Text>
              </View>
            ))}
          </View>
        ))}
        <View role="button" class="p-3 cursor-pointer" onPress={() => go("首次设置")}>
          <Text class="text-teal-300">{t("设置向导 ↗")}</Text>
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
          <Text class={"font-bold flex-1 text-lg " + ink}>{t(page())}</Text>
          {busy() ? <Text class={muted}>{t("正在处理…")}</Text> : null}
          {button(colorScheme() === "dark" ? "浅色" : "深色", () =>
            setColorScheme(colorScheme() === "dark" ? "light" : "dark"),
          )}
          {button("刷新", reload)}
          {button("退出", () =>
            ask("退出登录", "当前会话将结束，未保存的修改会丢失。", async () => {
              try {
                await api("logout", {})
              } finally {
                m.logout()
              }
            }),
          )}
        </View>
        {m.defaultPassword ? (
          <View class={row}>
            <Text class="text-amber-700 dark:text-amber-400">{t("正在使用默认密码")}</Text>
            {button("修改密码", () => {
              m.settingsTab = "web"
              go("系统设置")
            })}
          </View>
        ) : null}
        {dirty() ? (
          <View class={row}>
            <Text class={"flex-1 " + muted}>{t("有未保存的修改")}</Text>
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
                <Text class={muted}>{tf("环境变量优先于文件 · {0}", m.cfg.overrides.join(", "))}</Text>
              ) : null,
            )}
            {render(() =>
              m.state.daemon === "reloading" ? (
                <Text class="text-teal-700 dark:text-teal-400">{t("正在验证并加载新配置…")}</Text>
              ) : m.state.daemon === "pending" ? (
                <Text class="text-amber-600">{t("新配置未通过在线检查，正在使用上次有效配置。")}</Text>
              ) : null,
            )}
            <View class="relative">
              <View
                style={busy() ? { pointerEvents: "none" } : undefined}
                class={busy() ? "opacity-55" : ""}
                accessibilityState={{ busy: busy(), disabled: busy() }}
              >
                {render(() => content(page()))}
              </View>
              {busy() ? (
                <View
                  style={{ position: "absolute", top: 0, right: 0, bottom: 0, left: 0, zIndex: 30 }}
                  class="rounded-2xl bg-white/50 dark:bg-slate-950/50 items-center justify-center cursor-wait"
                >
                  <View class="flex-row items-center gap-2.5 px-5 py-3 rounded-xl border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-900 shadow-lg">
                    <View class="w-4 h-4 rounded-full border-2 border-teal-600 border-t-transparent animate-spin" />
                    <Text class={"text-sm font-medium " + ink}>{t(busyLabel())}</Text>
                  </View>
                </View>
              ) : null}
            </View>
          </View>
        </Scroll>
      )}
    </View>
  )
}
function confirmDialog(d: any) {
  return (
    <Dialog
      animation="none"
      accessibilityLabel={d.title}
      backdropClass="bg-black/50"
      class="items-center justify-center p-5"
      style={{ width: windowSize().width, height: windowSize().height }}
    >
      <View class={panel + " max-w-[540px] w-full shadow-2xl"}>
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
            d.label === t("确认执行") ? "danger" : "primary",
          )}
        </View>
      </View>
    </Dialog>
  )
}
// Events carry invalidations only. Requests still require valid cookie or bearer auth.
let generation = 0
async function listen(id: number) {
  try {
    while (id === generation) {
      const response = await fetch("/api/v1/events", {
        signal: AbortSignal.timeout(300000),
        credentials: "same-origin",
        headers: m.token ? { Authorization: "Bearer " + m.token } : {},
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
  if (polling || busy() || booting() || page() === "登录") return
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
      if (
        state.daemon !== m.state.daemon ||
        Math.abs((state.next || 0) - (m.state.next || 0)) > 500 ||
        Math.abs((state.nextSeed || 0) - (m.state.nextSeed || 0)) > 500 ||
        Math.abs((state.nextRepair || 0) - (m.state.nextRepair || 0)) > 500
      ) {
        m.state = state
        refresh()
        await update()
        refresh()
      }
    }
  } catch {
    if (m.authenticated) say("连接中断，请刷新重试", true)
  } finally {
    polling = false
  }
}
function App() {
  setInterval(watch, 2500)
  return (
    <View class="flex-1 relative">
      {booting() ? (
        <View class="flex-1 bg-slate-100 dark:bg-slate-950" />
      ) : page() === "登录" ? (
        login()
      ) : (
        <View class="flex-1 flex-row">
          {!small() || menu() ? navigation() : null}
          {!small() || !menu() ? workspace() : null}
        </View>
      )}
      {toastStack()}
      {modal() ? confirmDialog(modal()) : null}
    </View>
  )
}
void restore()
mount(App)
