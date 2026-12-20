import { View, Text, Clipboard } from "nsh"
import { Input } from "nsh/base"
import {
  model as m,
  Data,
  clients,
  ask,
  act,
  api,
  button,
  choice,
  configure,
  date,
  diagnostics,
  dirty,
  get,
  heading,
  ink,
  input,
  muted,
  panel,
  payload,
  put,
  refresh,
  row,
  save,
  say,
  setLocale,
  syncHash,
  t,
  tf,
  toggle,
} from "./core"

const labels: Data = {
  host: "服务地址",
  auth_key: "API Auth Key",
  expected_user_id: "绑定用户 ID",
  tracker_domains: "可信 Tracker 域名",
  batch_size: "查询批量",
  rate_limit_rps: "每秒请求",
  download_concurrency: "下载并发",
  timeout: "超时",
  max_retries: "重试次数",
  retry_backoff: "重试间隔",
  proxy_mode: "默认网络代理",
  proxy: "代理",
  user_agent: "User-Agent",
  id: "唯一 ID",
  name: "显示名称",
  type: "下载器类型",
  url: "连接地址",
  username: "用户名",
  password: "密码",
  enabled: "启用",
  tls_skip_verify: "跳过 TLS 验证",
  headers: "自定义请求头（JSON）",
  mode: "种子读取方式",
  root: "种子目录",
  port: "端口",
  pool_size: "连接池大小",
  only_completed: "仅完种",
  exclude_states: "排除状态",
  min_size: "最小体积",
  max_size: "最大体积",
  min_seeding_time: "最短做种时间",
  enable_cross_seed: "允许跨站辅种",
  enable_takeover: "允许异号接管",
  takeover_mode: "接管方式",
  replace_verify_timeout: "替换校验超时",
  ignore_foreign_users: "忽略用户 ID",
  only_takeover_users: "仅接管用户 ID",
  category: "分类",
  auto_create_category: "自动创建分类",
  auto_tmm: "自动管理",
  tags: "标签",
  inherit_source_tags: "继承原标签",
  cross_seed_extra_tags: "辅种附加标签",
  takeover_extra_tags: "接管附加标签",
  upload_limit: "上传限速",
  download_limit: "下载限速",
  ratio_limit: "分享率限制",
  seeding_time_limit: "做种时间限制",
  inactive_seeding_time_limit: "非活跃时间限制",
  bandwidth_priority: "带宽优先级",
  honors_session_limits: "遵循全局限制",
  skip_checking: "跳过校验",
  layout_mismatch_policy: "布局不一致时",
  content_layout: "目录布局",
  add_paused: "添加后暂停",
  sequential_download: "顺序下载",
  first_last_piece_prio: "优先首尾分片",
  max_add_per_run: "每轮上限",
  add_interval: "添加间隔",
  link_dir: "硬链接目录",
  ratio_group: "分享率组",
  throttle: "限速组",
  group: "分组",
  remove_at_ratio: "达到分享率后移除",
  interval: "巡检间隔",
  jitter: "随机延迟",
  run_on_start: "启动或重载时立即巡检",
  webhook: "通知地址",
  notify_proxy: "通知代理",
  notify_on: "通知条件",
  notify_format: "通知渠道",
  chat_id: "Telegram Chat ID",
  callback_enabled: "启用下载器事件回调",
  listen: "独立回调监听地址",
  token: "回调令牌（可选）",
  backend: "存储方式",
  max_size_mb: "容量上限 (MB)",
  max_entries: "最大条数",
  auto_prune: "自动清理",
  ttl: "有效期",
  prune_orphans_after: "孤儿保留期",
  hit_ttl: "命中有效期",
  miss_ttl: "未命中有效期",
  negative_cache: "缓存未命中",
  auto_refresh_on_stale_id: "ID 过期时刷新",
  level: "日志级别",
  format: "格式",
  file_enabled: "写入文件",
  max_files: "保留文件数",
  channel: "更新通道",
  allow_prerelease: "允许预览版",
  mirror: "镜像地址",
}
for (const [name, title] of Object.entries({
  trackers: "Tracker",
  categories: "分类",
  tags: "标签",
  paths: "路径",
})) {
  labels["include_" + name] = "包含" + title
  labels["exclude_" + name] = "排除" + title
}
const options: Data = {
  type: "qbittorrent transmission deluge rtorrent",
  mode: "api local webdav ftp ftps sftp ssh",
  takeover_mode: "update_tracker replace",
  skip_checking: "auto always never",
  layout_mismatch_policy: "auto_rename recheck_paused skip",
  content_layout: "original subfolder no_subfolder",
  notify_format: "json telegram bark wechat feishu dingtalk discord",
  notify_on: "changes always failure success",
  backend: "sqlite memory",
  level: "error warn info debug trace",
  format: "pretty json",
  channel: "stable dev",
  proxy_mode: "system direct",
}
const titles = {
  qbittorrent: "qBittorrent",
  transmission: "Transmission",
  deluge: "Deluge",
  rtorrent: "rTorrent",
  update_tracker: "更新 Tracker",
  replace: "替换任务",
  auto_rename: "自动重命名",
  recheck_paused: "暂停并校验",
  skip: "跳过",
  local: "本机文件",
  api: "下载器 API",
  changes: "发生变化",
  always: "始终",
  failure: "失败",
  success: "成功",
  auto: "自动",
  never: "从不",
  json: "JSON",
  wechat: "企业微信",
  feishu: "飞书",
  dingtalk: "钉钉",
  system: "系统代理",
  direct: "直连",
}
const secret = new Set(
  "auth_key password headers proxy webhook chat_id token notify_proxy mirror".split(" "),
)
const extra: Data = {
  enabled: true,
  timeout: "15s",
  tls_skip_verify: false,
  pool_size: 4,
  port: 0,
  expected_user_id: 0,
  remove_at_ratio: false,
  channel: "stable",
  proxy_mode: "system",
  callback_enabled: false,
}
const hints: Data = {
  auth_key: "只填密钥，不带 Bearer",
  proxy: "留空跟随默认，填 direct 直连，或代理 URL",
  notify_proxy: "留空跟随默认，填 direct 直连，或代理 URL",
  upload_limit: "0 或 10MiB/s",
  max_add_per_run: "0 表示不限",
  link_dir: "下载器可见的绝对路径",
  url: "http://127.0.0.1:8080",
  interval: "例如 1h",
  min_size: "例如 50MiB",
  headers: '{"X-Header":"value"}',
}
function field(path: string) {
  const key = path.split(".").pop()!
  const base = path.replace(/^clients\.\d+\.(seed\.)/, "$1")
  const custom = base !== path
  const own = get(path)
  const fallback = (custom ? get(base) : undefined) ?? get(base, m.defaults) ?? extra[key]
  const val =
    own ??
    (key === "mode"
      ? get(path.split(".torrent_source")[0] + ".type") === "qbittorrent"
        ? "api"
        : "local"
      : fallback) ??
    ""
  const title = t(labels[key] || key)
  const masked = secret.has(key)
  const retained = own?.$keep
  const maskPreview = typeof own?.$mask === "string" ? own.$mask : ""
  const defaultValue =
    retained || (!own && own !== 0 && ["expected_user_id", "port"].includes(key))
      ? ""
      : Array.isArray(val)
        ? val.join(", ")
        : typeof val === "object"
          ? JSON.stringify(val)
          : String(val)
  function edit(value: string) {
    const saved = get(path, m.cfg.raw)
    const shouldRefreshVerify =
      ((path === "yemapt.auth_key" || path === "yemapt.host") && Boolean(m.verifiedAccountSig)) ||
      (path.startsWith("clients.") && Boolean(m.verifiedClientsSig))
    if (masked && !value && saved?.$keep) {
      put(path, saved, shouldRefreshVerify)
      return
    }
    if (key === "headers") {
      try {
        put(path, value ? JSON.parse(value) : undefined, false)
      } catch {
        put(path, value, false)
      }
    } else if (Array.isArray(fallback))
      put(
        path,
        value
          .split(/[,，]/)
          .map((s) => s.trim())
          .filter(Boolean),
        false,
      )
    else if (!value && typeof fallback !== "string") put(path, undefined, false)
    else if (typeof fallback === "number")
      put(path, Number.isFinite(+value) ? +value : value, false)
    else
      put(
        path,
        value ||
          ([
            "webhook",
            "notify_proxy",
            "proxy",
            "mirror",
            "listen",
            "link_dir",
            "chat_id",
            "token",
          ].includes(key)
            ? undefined
            : ""),
        shouldRefreshVerify,
      )
  }
  function select(v: string) {
    put(path, v, false)
    if (key === "type") {
      const c = path.slice(0, -4)
      put(c + "torrent_source.mode", v === "qbittorrent" ? "api" : "local", false)
    }
    refresh()
  }
  const opts = options[key]
    ?.split(" ")
    .filter(
      (v: string) =>
        v !== "api" || get(path.split(".torrent_source")[0] + ".type") === "qbittorrent",
    )
  return (
    <View class="gap-2">
      <View class={row}>
        <Text class={"text-sm font-medium " + ink}>{title}</Text>
        {maskPreview ? (
          <Text class="text-xs font-mono text-teal-700 dark:text-teal-400">
            {tf("当前：{0}", maskPreview)}
          </Text>
        ) : null}
        {custom && own === undefined ? <Text class={muted}>{t("继承全局")}</Text> : null}
        {own !== undefined && !["id", "type", "url"].includes(key) ? (
          <View role="button" class="cursor-pointer" onPress={() => put(path, undefined)}>
            <Text class="text-xs text-teal-600">
              {t(custom ? "恢复继承" : masked ? "清除" : "重置")}
            </Text>
          </View>
        ) : null}
      </View>
      {opts ? (
        choice(val, opts, select, titles)
      ) : typeof val === "boolean" ? (
        toggle(val, (v) => put(path, v), title)
      ) : (
        <Input
          accessibilityLabel={title}
          class={input}
          masked={masked}
          autoComplete="off"
          autoCapitalize="none"
          autoCorrect={false}
          defaultValue={defaultValue}
          placeholder={
            maskPreview
              ? tf("{0}（留空保留）", maskPreview)
              : retained
                ? t("已设置，留空保留")
                : Array.isArray(val)
                  ? t("用逗号分隔")
                  : t(hints[key] || "可选")
          }
          onChange={(e) => edit(e.value)}
        />
      )}
    </View>
  )
}
function fields(prefix: string, names: string) {
  return (
    <View class="gap-4">
      {names
        .split(" ")
        .filter(Boolean)
        .map((k) => field(prefix + "." + k))}
    </View>
  )
}
function fold(title: string, body: () => any) {
  const open = m.folds?.[title]
  return (
    <View class="gap-3">
      <View
        role="button"
        class="py-2 cursor-pointer"
        onPress={() => {
          m.folds ??= {}
          m.folds[title] = !open
          refresh()
        }}
      >
        <Text class={"font-semibold " + ink}>
          {open ? "−  " : "＋  "}
          {t(title)}
        </Text>
      </View>
      {open ? body() : null}
    </View>
  )
}
function mapping(path: string, title: string) {
  const maps = Array.isArray(get(path)) ? get(path) : []
  return (
    <View class="gap-3">
      {heading(title, "按最长目录前缀匹配。左侧填下载器路径，右侧填映射后的路径。")}
      {maps.map((item: Data, i: number) => (
        <View class="gap-2">
          {["from", "to"].map((k) => (
            <Input
              class={input}
              defaultValue={item[k]}
              placeholder={k === "from" ? "下载器目录" : "映射目录"}
              onChange={(e) => put(path + "." + i + "." + k, e.value, false)}
            />
          ))}
          {button("删除映射", () =>
            put(
              path,
              maps.filter((_: any, j: number) => i !== j),
            ),
          )}
        </View>
      ))}
      {button("添加映射", () => put(path, [...maps, { from: "", to: "" }]))}
    </View>
  )
}
function authKeySignature(): string {
  const key = get("yemapt.auth_key")
  const file = get("yemapt.auth_key_file") || ""
  const host = get("yemapt.host") || ""
  const rawKey = key?.$keep ? "$keep" : typeof key === "string" ? key.trim() : ""
  return `${host}\0${file}\0${rawKey}`
}
function isAccountVerified(): boolean {
  const sig = authKeySignature()
  if (m.verifiedAccountSig && m.verifiedAccountSig === sig) return true
  const saved = m.cfg?.raw?.yemapt
  const key = get("yemapt.auth_key")
  const uid = get("yemapt.expected_user_id")
  return Boolean(
    uid &&
      (key?.$keep || get("yemapt.auth_key_file")) &&
      (get("yemapt.host") || "") === (saved?.host || ""),
  )
}
function setWizardStatus(step: number, ok: boolean, text: string) {
  m.wizardStatus ??= {}
  m.wizardStatus[step] = { ok, text }
  refresh()
}
function formatClientCheck(rows: Data[]): string {
  if (rows.length === 1) {
    return "检查通过 · " + rows[0].tasks + " 项任务，已抽检 " + rows[0].sampled + " 项"
  }
  return rows
    .map((c) => c.client + "：检查通过 · " + c.tasks + " 项任务，已抽检 " + c.sampled + " 项")
    .join(" / ")
}
function verifyAccount() {
  act(
    async () => {
      const r = await api("account", payload())
      put("yemapt.expected_user_id", r.user_id)
      m.verifiedAccountSig = authKeySignature()
      m.verifiedAccountName = r.username || ""
      const msg = r.username
        ? tf("通过验证 {0}(uid:{1})", r.username, r.user_id)
        : tf("通过验证 uid:{0}", r.user_id)
      setWizardStatus(0, true, msg)
      say(msg)
    },
    "正在验证账号…",
    (err) => setWizardStatus(0, false, err),
  )
}
function clientsSignature(): string {
  return JSON.stringify(clients())
}
function isClientsVerified(): boolean {
  return (
    clients().length > 0 &&
    Boolean(m.verifiedClientsSig) &&
    m.verifiedClientsSig === clientsSignature()
  )
}
function verifyClients() {
  if (!clients().length) {
    const msg = t("请先添加一个下载器")
    setWizardStatus(1, false, msg)
    say(msg, true)
    return
  }
  diagnostics(
    "",
    (rows) => {
      m.verifiedClientsSig = clientsSignature()
      setWizardStatus(1, true, formatClientCheck(rows))
    },
    (err) => setWizardStatus(1, false, err),
    true,
  )
}
export function account(wizard = false) {
  return (
    <View class={panel}>
      {heading(
        "YemaPT 账号",
        wizard
          ? "个人中心 → 安全设置 → API Auth Key。验证通过后即可进入下一步。"
          : "个人中心 → 安全设置 → API Auth Key。验证后可绑定用户 ID。",
      )}
      {get("yemapt.auth_key_file") ? (
        <Text class={muted}>{t("正在使用主机密钥文件")}</Text>
      ) : (
        field("yemapt.auth_key")
      )}
      {wizard ? null : field("yemapt.expected_user_id")}
      {wizard ? null : button("验证并绑定账号", verifyAccount)}
      {fold("站点和连接参数", () =>
        fields(
          "yemapt",
          "host tracker_domains batch_size rate_limit_rps download_concurrency timeout max_retries retry_backoff proxy user_agent",
        ),
      )}
    </View>
  )
}
function policy(base = "seed") {
  const common = "enable_cross_seed category tags upload_limit max_add_per_run add_paused"
  const more = Object.keys(m.defaults.seed.policy).filter(
    (k) =>
      !common.split(" ").includes(k) &&
      !k.includes("takeover") &&
      !k.includes("foreign_users") &&
      !k.includes("replace_verify"),
  )
  return (
    <View class={panel}>
      {heading(
        base === "seed" ? "全局辅种策略" : "独立辅种策略",
        "列表整体覆盖，限速使用 10MiB/s 等单位。",
      )}
      {fields(base + ".policy", common)}
      {fold("任务筛选", () =>
        fields(base + ".filter", Object.keys(m.defaults.seed.filter).join(" ")),
      )}
      {fold("布局、限速和高级选项", () =>
        fields(
          base + ".policy",
          more.join(" ") + " link_dir throttle ratio_group group remove_at_ratio",
        ),
      )}
      {fold("异号接管 · 谨慎启用", () => (
        <View class="gap-4">
          <Text class="text-rose-600">
            接管会改变任务归属。替换模式会移除原任务，仅操作获授权的下载器。
          </Text>
          {fields(
            base + ".policy",
            "enable_takeover takeover_mode replace_verify_timeout ignore_foreign_users only_takeover_users takeover_extra_tags",
          )}
        </View>
      ))}
    </View>
  )
}
export function add() {
  let i = 1
  while (clients().some((c: Data) => c.id === "nas-" + i)) i++
  m.index = clients().length
  put("clients", [
    ...clients(),
    { type: "qbittorrent", id: "nas-" + i, url: "http://127.0.0.1:8080", username: "admin" },
  ])
}
export function downloader(wizard = false) {
  const index = Math.min(m.index, clients().length - 1)
  const c = clients()[index],
    base = "clients." + index
  const mode = c?.torrent_source?.mode || (c?.type === "qbittorrent" ? "api" : "local")
  const selected = m.diagnostics[c?.id]
  return (
    <View class="gap-4">
      <View class="flex-row items-center flex-wrap gap-3 pt-1">
        {clients().map((v: Data, i: number) => {
          const label = v.name || v.id || "未命名"
          return (
            <View class="relative">
              {button(
                label,
                () => {
                  m.index = i
                  refresh()
                },
                i === index ? "primary" : "plain",
              )}
              <View
                role="button"
                accessibilityLabel={tf("移除下载器 {0}", label)}
                onPress={() =>
                  ask(
                    "移除下载器",
                    label + " 将从配置移除。已有种子不受影响。",
                    () => {
                      const next = clients().filter((_: any, j: number) => j !== i)
                      m.index = Math.max(0, Math.min(m.index, next.length - 1))
                      put("clients", next)
                    },
                    "移除",
                  )
                }
                class="absolute -top-1.5 -right-1.5 w-5 h-5 rounded-full bg-rose-600 hover:bg-rose-700 items-center justify-center cursor-pointer shadow"
              >
                <Text class="text-white text-xs font-bold leading-none">×</Text>
              </View>
            </View>
          )
        })}
        {button("＋ 添加下载器", add)}
      </View>
      {c ? (
        <View class={panel}>
          {heading(
            "连接信息",
            !wizard && selected
              ? "检查通过 · " + selected.tasks + " 项任务，已抽检 " + selected.sampled + " 项"
              : "容器内的 127.0.0.1 指向容器自身。",
          )}
          {fields(
            base,
            "type id name enabled url" + (c.type === "deluge" ? "" : " username") + " password",
          )}
          {fold("高级连接设置", () => fields(base, "timeout tls_skip_verify proxy headers"))}
          {heading("种子元数据")}
          {field(base + ".torrent_source.mode")}
          {mode !== "api" ? (
            <View class="gap-4">
              {fields(
                base + ".torrent_source",
                (mode === "local"
                  ? ""
                  : (mode === "webdav" ? "url" : "host port") + " username password pool_size ") +
                  "root",
              )}
              {["ssh", "sftp", "ftps", "webdav"].includes(mode) ? (
                <Text class={muted}>私钥、known_hosts 和 CA 文件请在主机配置中指定。</Text>
              ) : null}
              {mapping(base + ".torrent_source.path_mappings", "种子路径映射")}
            </View>
          ) : null}
          {fold("数据目录", () => mapping(base + ".data_path_mappings", "文件路径映射"))}
          {wizard ? null : (
            <View class={row}>
              {button("测试连接", () => diagnostics(c.id, undefined, undefined, true), "primary")}
            </View>
          )}
        </View>
      ) : (
        <Text class={muted}>添加一个下载器开始配置。</Text>
      )}
      {c && !wizard ? policy(base + ".seed") : null}
    </View>
  )
}
function summaryItem(label: string, value: string) {
  return (
    <View class="flex-row items-center justify-between gap-4 py-1.5 border-b border-slate-100 dark:border-slate-800">
      <Text class={muted}>{t(label)}</Text>
      <Text class={"text-sm font-medium " + ink}>{value}</Text>
    </View>
  )
}
function wizardSummary() {
  const uid = get("yemapt.expected_user_id")
  const authKey = get("yemapt.auth_key")
  const keyText = get("yemapt.auth_key_file")
    ? t("正在使用主机密钥文件")
    : authKey?.$mask
      ? authKey.$mask
      : authKey?.$keep || (typeof authKey === "string" && authKey.trim())
        ? t("已配置")
        : t("未配置")
  const host = get("yemapt.host") || m.defaults?.yemapt?.host || ""
  const pol = (k: string) => get("seed.policy." + k) ?? get("seed.policy." + k, m.defaults)
  const crossSeed = pol("enable_cross_seed") !== false
  const takeover = Boolean(pol("enable_takeover"))
  const takeoverMode = titles[pol("takeover_mode") as keyof typeof titles] || pol("takeover_mode")
  const category = pol("category") || t("未设置")
  const tags = Array.isArray(pol("tags")) && pol("tags").length ? pol("tags").join(", ") : t("未设置")
  const uploadLimit = pol("upload_limit") || "0"
  const maxAdd = pol("max_add_per_run")
  const addPaused = Boolean(pol("add_paused"))
  const layoutPolicy =
    titles[pol("layout_mismatch_policy") as keyof typeof titles] || pol("layout_mismatch_policy")
  const scheduledSeed = Boolean(
    get("daemon.tasks.seed.enabled") ?? get("daemon.tasks.seed.enabled", m.defaults),
  )
  const scheduledRepair = Boolean(
    get("daemon.tasks.repair.enabled") ?? get("daemon.tasks.repair.enabled", m.defaults),
  )
  const list = clients()
  return (
    <View class="gap-4">
      <View class={panel}>
        {heading("重点配置摘要", "核对以下重点配置，确认无误后点击「保存并预演」。")}
        <View class="gap-1">
          <Text class={"text-sm font-semibold " + ink}>{t("YemaPT 账号")}</Text>
          {summaryItem(
            "绑定用户 ID",
            uid
              ? m.verifiedAccountName
                ? `${m.verifiedAccountName} (uid:${uid})`
                : `uid:${uid}`
              : t("未设置"),
          )}
          {summaryItem("API Auth Key", keyText)}
          {summaryItem("服务地址", String(host))}
        </View>
        <View class="gap-2 pt-2">
          <Text class={"text-sm font-semibold " + ink}>
            {t("下载器")} ({list.length})
          </Text>
          {list.length ? (
            list.map((c: Data) => {
              const mode = c.torrent_source?.mode || (c.type === "qbittorrent" ? "api" : "local")
              const typeLabel = titles[c.type as keyof typeof titles] || c.type
              const modeLabel = t(titles[mode as keyof typeof titles] || mode)
              return (
                <View class="rounded-xl border border-slate-200 dark:border-slate-700 px-3.5 py-2.5 gap-1">
                  <View class={row}>
                    <Text class={"font-semibold text-sm flex-1 " + ink}>{c.name || c.id}</Text>
                    <Text class={muted}>
                      {typeLabel} · {c.enabled === false ? t("已停用") : t("启用")}
                    </Text>
                  </View>
                  <Text class={muted}>
                    {c.url} · {t("种子读取方式")}: {modeLabel}
                  </Text>
                </View>
              )
            })
          ) : (
            <Text class={muted}>{t("未配置")}</Text>
          )}
        </View>
        <View class="gap-1 pt-2">
          <Text class={"text-sm font-semibold " + ink}>{t("全局辅种策略")}</Text>
          {summaryItem("允许跨站辅种", t(crossSeed ? "开启" : "关闭"))}
          {summaryItem(
            "允许异号接管",
            takeover ? `${t("开启")} (${t(String(takeoverMode))})` : t("关闭"),
          )}
          {summaryItem("分类", String(category))}
          {summaryItem("标签", String(tags))}
          {summaryItem("上传限速", String(uploadLimit))}
          {summaryItem("每轮上限", maxAdd ? String(maxAdd) : t("不限"))}
          {summaryItem("添加后暂停", t(addPaused ? "是" : "否"))}
          {summaryItem("布局不一致时", t(String(layoutPolicy)))}
          {summaryItem("定时辅种", t(scheduledSeed ? "开启" : "关闭"))}
          {summaryItem("定时修复", t(scheduledRepair ? "开启" : "关闭"))}
        </View>
      </View>
    </View>
  )
}
function wizardFeedback(step: number) {
  const status = m.wizardStatus?.[step]
  if (!status?.text) return null
  return (
    <View
      class={
        "flex-row items-center gap-2.5 rounded-xl border px-4 py-3 " +
        (status.ok
          ? "border-teal-200 dark:border-teal-800 bg-teal-50 dark:bg-teal-950/40"
          : "border-rose-200 dark:border-rose-800 bg-rose-50 dark:bg-rose-950/40")
      }
    >
      <View
        class={
          "w-5 h-5 rounded-full items-center justify-center " +
          (status.ok ? "bg-teal-600" : "bg-rose-600")
        }
      >
        <Text class="text-white text-xs font-bold leading-none">{status.ok ? "✓" : "!"}</Text>
      </View>
      <Text
        class={
          "text-sm flex-1 " +
          (status.ok ? "text-teal-800 dark:text-teal-300" : "text-rose-700 dark:text-rose-300")
        }
      >
        {status.text}
      </Text>
    </View>
  )
}
export function settings(name: string) {
  if (name === "首次设置") {
    const step = m.step || 0
    return (
      <View class="gap-4">
        {heading(
          ["01   绑定账号", "02   连接下载器", "03   辅种偏好", "04   检查与预演"][step],
          "按需填写，可随时返回。新建配置默认关闭自动巡检。",
        )}
        {[() => account(true), () => downloader(true), () => policy(), wizardSummary][step]()}
        {wizardFeedback(step)}
        <View class={row}>
          {step
            ? button("上一步", () => {
                m.step = step - 1
                refresh()
              })
            : null}
          {step === 0 ? button("验证", verifyAccount, "plain", isAccountVerified()) : null}
          {step === 1
            ? button("测试连接", verifyClients, "plain", isClientsVerified() || !clients().length)
            : null}
          {step < 3
            ? button(
                "下一步",
                () => {
                  m.step = step + 1
                  if (!clients().length) add()
                  refresh()
                },
                "primary",
                (step === 0 && !isAccountVerified()) || (step === 1 && !isClientsVerified()),
              )
            : button("保存并预演", () => save(() => m.preview()), "primary")}
        </View>
      </View>
    )
  }
  if (name === "下载器") return downloader()
  if (name === "辅种策略") return policy()
  if (name === "自动巡检") {
    const nextSeed = m.state.nextSeed ?? m.state.next ?? 0
    const nextRepair = m.state.nextRepair ?? 0
    const stab = m.schedulerTab || "seed"
    const stabs: [string, string][] = [
      ["seed", "定时辅种"],
      ["repair", "定时修复"],
      ["callback", "下载器事件回调"],
    ]
    const browserOrigin = (globalThis as any).location?.origin
    const fallbackOrigin = (
      typeof m.state.origin === "string" && /^https?:\/\//.test(m.state.origin)
        ? m.state.origin
        : typeof browserOrigin === "string" && /^https?:\/\//.test(browserOrigin)
          ? browserOrigin
          : "http://127.0.0.1:28732"
    ).replace(/\/+$/, "")
    const rawOrigins: { url: string; label: string }[] = Array.isArray(m.state.origins)
      ? m.state.origins.filter(
          (item: any) => typeof item?.url === "string" && /^https?:\/\//.test(item.url),
        )
      : []
    const originOptions = rawOrigins.length
      ? rawOrigins
      : [{ url: fallbackOrigin, label: "当前访问" }]
    const selectedOrigin = (
      originOptions.some((o) => o.url === m.callbackOrigin)
        ? m.callbackOrigin
        : originOptions[0].url
    ).replace(/\/+$/, "")
    const webhookUrl = selectedOrigin + "/api/webhook"
    const cbClient = m.callbackClient || "qbittorrent"
    const cbExamples: Record<string, { label: string; guide: string; code: string }> = {
      qbittorrent: {
        label: "qBittorrent",
        guide: "打开 qBittorrent → 设置 → 下载 → 勾选「Torrent 完成时运行外部程序」，填入下方命令：",
        code: `curl -fsS --max-time 5 -X POST "${webhookUrl}?info_hash=%I"`,
      },
      transmission: {
        label: "Transmission",
        guide:
          '在 settings.json 中开启 "script-torrent-done-enabled": true 并指向可执行脚本（chmod +x），脚本内容如下：',
        code: `#!/bin/sh\ncurl -fsS --max-time 5 -X POST "${webhookUrl}?info_hash=$TR_TORRENT_HASH"`,
      },
      deluge: {
        label: "Deluge",
        guide:
          "启用 Execute 插件，在「Torrent Complete」事件中添加可执行脚本（第 1 个参数 $1 即为 info_hash）：",
        code: `#!/bin/sh\ncurl -fsS --max-time 5 -X POST "${webhookUrl}?info_hash=$1"`,
      },
      rtorrent: {
        label: "rTorrent",
        guide: "在 ~/.rtorrent.rc 中添加以下规则并重启 rTorrent：",
        code: `method.set_key = event.download.finished,ympt_hook,"execute.nothrow.bg=curl,-fsS,--max-time,5,-X,POST,\\"${webhookUrl}?info_hash=$d.hash=\\""`,
      },
    }
    const activeExample = cbExamples[cbClient] || cbExamples.qbittorrent
    const copyText = (text: string) =>
      act(async () => {
        const result = await Clipboard.writeText(text)
        say(result === "failed" ? "无法访问剪贴板" : "已复制到剪贴板", result === "failed")
      })
    return (
      <View class="gap-4">
        <View class="flex-row flex-wrap gap-2 border-b border-slate-200 dark:border-slate-700 pb-3">
          {stabs.map(([id, label]) => (
            <View
              role="button"
              accessibilityLabel={t(label)}
              onPress={() => {
                m.schedulerTab = id
                syncHash()
                refresh()
              }}
              class={
                "px-4 py-2 rounded-lg cursor-pointer " +
                (stab === id
                  ? "bg-teal-700"
                  : "bg-slate-100 hover:bg-slate-200 dark:bg-slate-800 dark:hover:bg-slate-700")
              }
            >
              <Text class={"text-sm font-semibold " + (stab === id ? "text-white" : ink)}>
                {t(label)}
              </Text>
            </View>
          ))}
        </View>
        {stab === "seed" ? (
          <View class={panel}>
            {heading(
              "定时辅种 (seed)",
              "按计划扫描下载器并自动跨站辅种或接管。使用 ympt daemon 启动调度，开启后会自动写入下载器。",
            )}
            {m.state.daemon === "active" && nextSeed > 0 ? (
              <Text class="text-sm text-teal-700 dark:text-teal-400">
                {tf("下次辅种  {0}", date(nextSeed))}
              </Text>
            ) : null}
            {fields("daemon.tasks.seed", "enabled interval jitter run_on_start")}
            <View class={row}>
              {button("先预演", () => m.preview("preview"))}
              {m.state.daemon === "active" && nextSeed > 0
                ? button(
                    "立即执行辅种",
                    () =>
                      ask(
                        "立即执行辅种",
                        "按已生效的策略执行整轮辅种任务，可能自动添加或接管种子。未保存的修改不参与本轮。",
                        async () => {
                          await api("daemon/run", {
                            task: "seed",
                            confirm: true,
                            revision: m.cfg.revision,
                          })
                          say("已提交辅种巡检，请在执行记录查看结果")
                        },
                        "开始辅种",
                      ),
                    "primary",
                  )
                : null}
            </View>
          </View>
        ) : stab === "repair" ? (
          <View class={panel}>
            {heading(
              "定时修复 (repair)",
              "定期扫描缺失文件的辅种任务，移除失效辅种（保留文件）并触发原种校验，与定时辅种独立配置。",
            )}
            {m.state.daemon === "active" && nextRepair > 0 ? (
              <Text class="text-sm text-teal-700 dark:text-teal-400">
                {tf("下次修复  {0}", date(nextRepair))}
              </Text>
            ) : null}
            {fields("daemon.tasks.repair", "enabled interval jitter run_on_start")}
            <View class={row}>
              {button("预演修复", () => m.preview("repair"))}
              {m.state.daemon === "active" && nextRepair > 0
                ? button(
                    "立即执行修复",
                    () =>
                      ask(
                        "立即执行修复",
                        "按已生效的配置执行整轮修复任务，会移除缺失文件的辅种任务（保留文件）并请求原种校验。",
                        async () => {
                          await api("daemon/run", {
                            task: "repair",
                            confirm: true,
                            revision: m.cfg.revision,
                          })
                          say("已提交修复巡检，请在执行记录查看结果")
                        },
                        "开始修复",
                      ),
                    "primary",
                  )
                : null}
            </View>
          </View>
        ) : (
          <View class="gap-4">
            <View class={panel}>
              {heading(
                "下载器事件回调",
                "下载器完种后立刻推送 info_hash 给 ympt，秒级触发跨站辅种，无需等待定时巡检。",
              )}
              {field("daemon.callback_enabled")}
              <View class="rounded-xl border border-slate-200 dark:border-slate-700 bg-slate-50 dark:bg-slate-800/70 p-3.5 gap-2">
                <View class={row}>
                  <Text class={"text-sm font-medium flex-1 " + ink}>{t("通用回调地址")}</Text>
                  {button("复制地址", () => copyText(webhookUrl))}
                </View>
                <Text class="text-xs font-mono text-teal-700 dark:text-teal-400">
                  {webhookUrl}
                </Text>
                {originOptions.length > 1 ? (
                  <View class="gap-1.5 pt-1">
                    <Text class={muted}>{t("选择检测到的可用地址（下方示例同步更新）：")}</Text>
                    <View class="flex-row flex-wrap gap-2">
                      {originOptions.map((item) => {
                        const active = item.url.replace(/\/+$/, "") === selectedOrigin
                        return (
                          <View
                            role="button"
                            accessibilityLabel={item.url}
                            onPress={() => {
                              m.callbackOrigin = item.url
                              refresh()
                            }}
                            class={
                              "px-3 py-1.5 rounded-lg border cursor-pointer " +
                              (active
                                ? "border-teal-700 bg-teal-700"
                                : "border-slate-300 dark:border-slate-600 bg-white dark:bg-slate-900 hover:bg-slate-100 dark:hover:bg-slate-800")
                            }
                          >
                            <Text class={"text-xs font-mono " + (active ? "text-white" : ink)}>
                              {item.url} ({t(item.label)})
                            </Text>
                          </View>
                        )
                      })}
                    </View>
                  </View>
                ) : null}
                <Text class={muted}>
                  {t(
                    "开启并保存后在 ympt daemon 模式下自动生效，默认无需令牌。支持 POST/GET ?info_hash=<哈希> 或 POST JSON {\"info_hash\":\"<哈希>\"}。",
                  )}
                </Text>
                <Text class={muted}>
                  {t(
                    "如果下载器在另一台主机或独立容器，请将地址中的 127.0.0.1 替换为下载器可访问的宿主机或容器地址。",
                  )}
                </Text>
              </View>
            </View>
            <View class={panel}>
              {heading("下载器配置示例", "选择你使用的下载器，复制对应示例即可接入。")}
              <View class="flex-row flex-wrap gap-2">
                {Object.entries(cbExamples).map(([id, item]) =>
                  button(
                    item.label,
                    () => {
                      m.callbackClient = id
                      refresh()
                    },
                    cbClient === id ? "primary" : "plain",
                  ),
                )}
              </View>
              <Text class={"text-sm " + ink}>{t(activeExample.guide)}</Text>
              <View class="rounded-xl border border-slate-200 dark:border-slate-700 bg-slate-900 dark:bg-slate-950 p-3.5 gap-2">
                <Text class="text-xs font-mono text-slate-100">{activeExample.code}</Text>
              </View>
              <View class={row}>
                {button("复制示例命令", () => copyText(activeExample.code), "primary")}
              </View>
            </View>
            <View class={panel}>
              {fold("高级设置（独立端口与令牌，可选）", () => fields("daemon", "listen token"))}
            </View>
          </View>
        )}
      </View>
    )
  }
  if (name === "消息通知")
    return (
      <View class={panel}>
        {heading("出站通知", "测试将发送一条实际通知，保存后由守护进程使用。")}
        {fields(
          "daemon",
          "notify_format notify_on webhook" +
            (get("daemon.notify_format") === "telegram" ? " chat_id" : "") +
            " notify_proxy",
        )}
        {button("发送测试通知", () =>
          ask(
            "测试通知",
            "向当前配置的地址发送一条测试消息。",
            async () => {
              await api("notify", payload())
              say("测试已发送")
            },
            "发送",
          ),
        )}
      </View>
    )
  if (name === "缓存管理")
    return (
      <View class={panel}>
        {heading("缓存策略")}
        {fields("cache", "enabled backend max_size_mb max_entries auto_prune")}
        {["local_pieces", "pt_pieces", "client_trackers"].map((k, i) =>
          fold(["本地分片", "站点索引", "Tracker"][i], () =>
            fields("cache." + k, Object.keys(m.defaults.cache[k]).join(" ")),
          ),
        )}
      </View>
    )
  const tab = m.settingsTab || "web"
  const tabs: [string, string][] = [
    ["web", "Web UI"],
    ["account", "YemaPT 账号"],
    ["more", "更多配置"],
  ]
  return (
    <View class="gap-4">
      <View class="flex-row flex-wrap gap-2 border-b border-slate-200 dark:border-slate-700 pb-3">
        {tabs.map(([id, label]) => (
          <View
            role="button"
            accessibilityLabel={t(label)}
            onPress={() => {
              m.settingsTab = id
              syncHash()
              refresh()
            }}
            class={
              "px-4 py-2 rounded-lg cursor-pointer " +
              (tab === id
                ? "bg-teal-700"
                : "bg-slate-100 hover:bg-slate-200 dark:bg-slate-800 dark:hover:bg-slate-700")
            }
          >
            <Text class={"text-sm font-semibold " + (tab === id ? "text-white" : ink)}>
              {t(label)}
            </Text>
          </View>
        ))}
      </View>
      {tab === "web" ? (
        <View class="gap-4">
          {webUiSettings()}
          {management()}
        </View>
      ) : tab === "account" ? (
        account()
      ) : (
        <View class={panel}>
          {heading("更多配置", "密钥文件、日志目录、数据库和 PID 文件路径仅允许在主机修改。")}
          {field("network.proxy_mode")}
          <Text class={muted}>
            {t("默认跟随系统代理并自动绕过本机与例外地址，可切换为全部直连；各模块仍可单独覆盖。")}
          </Text>
          {fields("logging", "level format file_enabled max_files")}
          {fold("更新偏好", () => fields("upgrade", "channel allow_prerelease proxy mirror"))}
          {m.cfg.backup
            ? button("恢复上次备份", () =>
                ask(
                  "恢复配置",
                  "当前文件将替换为上次保存前的版本，可能恢复自动巡检和异号接管。",
                  async () => {
                    configure(
                      await api("config/restore", { revision: m.cfg.revision, confirm: true }),
                    )
                    say("已恢复备份")
                  },
                  "恢复",
                ),
              )
            : null}
        </View>
      )}
    </View>
  )
}

function webUiDraft() {
  if (!m.systemDraft) {
    const s = m.system || {}
    m.systemDraft = {
      language: s.language || "zh-CN",
      maxAuthFailures: String(s.maxAuthFailures ?? 8),
      banDurationSecs: String(s.banDurationSecs ?? 3600),
      clickjackingProtection: s.clickjackingProtection ?? true,
      csrfProtection: s.csrfProtection ?? true,
      hostHeaderValidation: s.hostHeaderValidation ?? true,
      serverDomainsText: Array.isArray(s.serverDomains) ? s.serverDomains.join(", ") : "*",
    }
  }
  return m.systemDraft
}

function webUiSettings() {
  const d = webUiDraft()
  const langLabels: Data = {
    "zh-CN": "简体中文",
    "zh-TW": "繁體中文",
    en: "English",
  }
  function saveWebUi() {
    act(async () => {
      const maxAuthFailures = Number.parseInt(d.maxAuthFailures, 10)
      const banDurationSecs = Number.parseInt(d.banDurationSecs, 10)
      if (!Number.isFinite(maxAuthFailures) || maxAuthFailures < 1 || maxAuthFailures > 1000)
        throw Error("最大连续失败次数应在 1 到 1000 之间")
      if (!Number.isFinite(banDurationSecs) || banDurationSecs < 1 || banDurationSecs > 86400)
        throw Error("禁止访问时长应在 1 到 86400 秒之间")
      const serverDomains = d.serverDomainsText
        .split(/[,，\n]/)
        .map((s: string) => s.trim())
        .filter(Boolean)
      const updated = await api(
        "system",
        {
          language: d.language,
          maxAuthFailures,
          banDurationSecs,
          clickjackingProtection: d.clickjackingProtection,
          csrfProtection: d.csrfProtection,
          hostHeaderValidation: d.hostHeaderValidation,
          serverDomains,
        },
        "PATCH",
      )
      m.system = updated
      m.systemDraft = null
      setLocale(updated.language)
      refresh()
      say("Web UI 设置已保存并立即生效")
    })
  }
  return (
    <View class={panel}>
      {heading("Web UI 设置", "界面语言与安全策略保存在 system.yaml，保存后立即生效。")}
      <View class="gap-2">
        <Text class={"text-sm font-medium " + ink}>{t("界面语言")}</Text>
        {choice(
          d.language,
          ["zh-CN", "zh-TW", "en"],
          (v) => {
            d.language = v
            setLocale(v)
            refresh()
          },
          langLabels,
        )}
      </View>
      <View class="gap-2">
        <Text class={"text-sm font-medium " + ink}>{t("连续登录失败次数上限")}</Text>
        <Text class={muted}>{t("超过此次数后暂时禁止该 IP 登录")}</Text>
        <Input
          class={input}
          accessibilityLabel={t("连续登录失败次数上限")}
          defaultValue={d.maxAuthFailures}
          placeholder="8"
          onChange={(e) => (d.maxAuthFailures = e.value)}
        />
      </View>
      <View class="gap-2">
        <Text class={"text-sm font-medium " + ink}>{t("禁止此 IP 访问时长（秒）")}</Text>
        <Text class={muted}>{t("单位：秒，例如 60 或 3600")}</Text>
        <Input
          class={input}
          accessibilityLabel={t("禁止此 IP 访问时长（秒）")}
          defaultValue={d.banDurationSecs}
          placeholder="3600"
          onChange={(e) => (d.banDurationSecs = e.value)}
        />
      </View>
      <View class="gap-2">
        <Text class={"text-sm font-medium " + ink}>{t("启用点击劫持保护")}</Text>
        <Text class={muted}>
          {t("添加 X-Frame-Options 与 frame-ancestors 响应头，防止被嵌入 iframe")}
        </Text>
        {toggle(
          d.clickjackingProtection,
          (v) => {
            d.clickjackingProtection = v
            refresh()
          },
          "启用点击劫持保护",
        )}
      </View>
      <View class="gap-2">
        <Text class={"text-sm font-medium " + ink}>{t("启用跨站请求伪造 (CSRF) 保护")}</Text>
        <Text class={muted}>{t("校验 Origin 与 Sec-Fetch-Site，并使用 SameSite=Strict Cookie")}</Text>
        {toggle(
          d.csrfProtection,
          (v) => {
            d.csrfProtection = v
            refresh()
          },
          "启用跨站请求伪造 (CSRF) 保护",
        )}
      </View>
      <View class="gap-2">
        <Text class={"text-sm font-medium " + ink}>{t("启用 Host header 属性验证")}</Text>
        <Text class={muted}>{t("仅允许本机、IP 地址或下方域名列表中的 Host 访问")}</Text>
        {toggle(
          d.hostHeaderValidation,
          (v) => {
            d.hostHeaderValidation = v
            refresh()
          },
          "启用 Host header 属性验证",
        )}
      </View>
      <View class="gap-2">
        <Text class={"text-sm font-medium " + ink}>{t("服务器域名列表")}</Text>
        <Text class={muted}>{t("允许访问管理台的域名，用逗号分隔，支持 *.example.com 或 *")}</Text>
        <Input
          class={input}
          accessibilityLabel={t("服务器域名列表")}
          defaultValue={d.serverDomainsText}
          placeholder={t("例如 ympt.example.org, *.nas.local")}
          onChange={(e) => (d.serverDomainsText = e.value)}
        />
      </View>
      {button("保存 Web UI 设置", saveWebUi, "primary")}
    </View>
  )
}

function management() {
  let username = m.username,
    password = "",
    newPassword = "",
    confirm = ""
  function submit() {
    act(async () => {
      if (dirty()) throw Error(t("请先保存或放弃其他设置的修改"))
      if (!username.trim() || !password) throw Error(t("请输入用户名和当前密码"))
      if (newPassword !== confirm) throw Error(t("两次输入的新密码不一致"))
      if (username.trim() === m.username && !newPassword) throw Error(t("请修改用户名或填写新密码"))
      await api("credentials", { username, password, newPassword })
      m.logout()
      say("管理账号已更新，请重新登录")
    })
  }
  return (
    <View class={panel}>
      {heading("管理账号", "只改用户名时，新密码留空。保存后所有设备需重新登录。")}
      <Text class={muted}>{t("管理用户名")}</Text>
      <Input
        class={input}
        placeholder={t("管理用户名")}
        defaultValue={username}
        accessibilityLabel={t("管理用户名")}
        onChange={(e) => (username = e.value)}
      />
      <Input
        class={input}
        masked
        placeholder={t("当前密码")}
        accessibilityLabel={t("当前密码")}
        onChange={(e) => (password = e.value)}
      />
      <Input
        class={input}
        masked
        placeholder={t("新密码（至少 8 个字符）")}
        accessibilityLabel={t("新密码（至少 8 个字符）")}
        onChange={(e) => (newPassword = e.value)}
      />
      <Input
        class={input}
        masked
        placeholder={t("确认新密码")}
        accessibilityLabel={t("确认新密码")}
        onChange={(e) => (confirm = e.value)}
        onSubmit={submit}
      />
      {button("保存管理账号", submit, "primary")}
    </View>
  )
}
