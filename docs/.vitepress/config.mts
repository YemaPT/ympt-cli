import { defineConfig } from 'vitepress'

const repo = 'https://github.com/YemaPT/ympt-cli'
const branch = process.env.GITHUB_REF_NAME === 'main' ? 'main' : 'dev'
const groups = [
  ['从这里开始', [
    ['第一次辅种', 'guide/getting-started'], ['安装', 'guide/installation'],
    ['Web 管理台', 'guide/web'], ['升级与渠道', 'guide/upgrade'], ['从 yema 迁移', 'guide/migration'], ['常见问题', 'guide/faq']
  ]],
  ['下载器', [
    ['支持能力', 'clients/'], ['qBittorrent', 'clients/qbittorrent'], ['Transmission', 'clients/transmission'],
    ['Deluge', 'clients/deluge'], ['rTorrent', 'clients/rtorrent']
  ]],
  ['部署', [
    ['Docker 与 Compose', 'deployment/docker'], ['地址与目录映射', 'deployment/paths'],
    ['远程种子目录', 'deployment/remote']
  ]],
  ['使用与原理', [
    ['数据安全', 'concepts/safety'], ['分片匹配与布局', 'concepts/matching'], ['异号接管', 'features/takeover'],
    ['硬链接、回调与通知', 'advanced'], ['自动巡检', 'features/daemon'], ['缓存与历史', 'features/cache']
  ]],
  ['参考与开发', [
    ['配置字段与默认值', 'reference/config'], ['命令速查', 'reference/commands'],
    ['JSON 与退出码', 'reference/json'], ['贡献与测试', 'development/'], ['维护者发布流程', 'releasing']
  ]]
] as const

export default defineConfig({
  base: '/ympt-cli/',
  title: 'ympt-cli',
  description: 'YemaPT 辅种、做种管理与自动巡检工具',
  lastUpdated: true,
  sitemap: { hostname: 'https://yemapt.github.io/ympt-cli/' },
  head: [
    ['link', { rel: 'icon', type: 'image/png', sizes: '32x32', href: '/ympt-cli/logo-32.png' }],
    ['meta', { property: 'og:image', content: 'https://yemapt.github.io/ympt-cli/social.png' }]
  ],
  themeConfig: {
    logo: { src: '/logo-128.png', alt: '' },
    search: {
      provider: 'local',
      options: { locales: { root: { translations: {
        button: { buttonText: '搜索文档', buttonAriaLabel: '搜索文档' },
        modal: { noResultsText: '没有找到结果', resetButtonTitle: '清空', footer: { selectText: '选择', navigateText: '切换', closeText: '关闭' } }
      } } } }
    },
    socialLinks: [{ icon: 'github', link: repo }],
    footer: { message: 'ympt-cli · GPL-3.0-only' },
    i18nRouting: false
  },
  locales: {
    root: {
      label: '简体中文', lang: 'zh-CN',
      themeConfig: {
        nav: [
          { text: '入门', link: '/guide/getting-started' }, { text: '下载器', link: '/clients/' },
          { text: '命令', link: '/reference/commands' }, { text: '常见问题', link: '/guide/faq' },
          { text: '下载', link: repo + '/releases' }
        ],
        sidebar: groups.map(([text, links]) => ({
          text, items: links.map(([text, href]) => ({ text, link: '/' + href }))
        })),
        editLink: { pattern: repo + '/edit/' + branch + '/docs/:path', text: '在 GitHub 上改进此页' },
        outline: { label: '本页目录' }, docFooter: { prev: '上一页', next: '下一页' },
        lastUpdated: { text: '最近更新' }, sidebarMenuLabel: '打开目录', returnToTopLabel: '返回顶部'
      }
    },
    en: {
      label: 'English', lang: 'en', link: '/en/',
      description: 'Cross-seed completed torrents with YemaPT.',
      themeConfig: {
        nav: [{ text: 'Guide', link: '/en/' }, { text: 'Automation', link: '/en/automation' }, { text: 'Download', link: repo + '/releases' }],
        sidebar: [{ text: 'User guide', items: [
          {text: 'Installation & first run', link: '/en/'}, {text: 'Clients & Docker', link: '/en/clients'},
          {text: 'Automation & safety', link: '/en/automation'}, {text: 'Contributing', link: '/en/contributing'}
        ] }]
      }
    }
  }
})
