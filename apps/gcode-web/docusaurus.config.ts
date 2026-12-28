import {execFileSync} from 'node:child_process'
import {fileURLToPath} from 'node:url'
import type * as Preset from '@docusaurus/preset-classic'
import type {Config} from '@docusaurus/types'

const repositoryRoot = fileURLToPath(new URL('../../', import.meta.url))
const productName = execFileSync('bash', ['scripts/lib/product.sh', 'name'], {
  cwd: repositoryRoot,
  encoding: 'utf8'
}).trim()
const repositoryUrl = 'https://github.com/cagatayldzz/gcode'
const architectureRoot = `${repositoryUrl}/blob/main/docs/`
const architectureUrl = `${architectureRoot}index.md`

// The parts of a Markdown syntax tree node that the link rewrite reads.
type MarkdownNode = {
  type: string
  url?: string
  children?: MarkdownNode[]
}

// Keep architecture links relative in the source so they also work on GitHub.
function architectureLinks() {
  function rewrite(node: MarkdownNode) {
    if (node.type === 'link' && node.url) {
      const match = node.url.match(/^(?:\.\.\/){2,3}docs\/(.+)$/)
      if (match) node.url = architectureRoot + match[1]
    }
    node.children?.forEach(rewrite)
  }
  return rewrite
}

const config: Config = {
  title: productName,
  tagline: 'A native macOS workspace for code, terminals, and Git.',
  url: process.env.DOCS_ORIGIN ?? 'https://cagatayldzz.github.io',
  baseUrl: `${(process.env.DOCS_BASE ?? '/').replace(/\/$/, '')}/`,
  onBrokenLinks: 'throw',
  onBrokenAnchors: 'throw',
  markdown: {
    format: 'detect',
    hooks: {
      onBrokenMarkdownLinks: 'throw',
    }
  },
  customFields: {
    downloadUrl: `${repositoryUrl}/releases/latest`,
    architectureUrl
  },
  presets: [
    ['classic', {
      docs: {
        path: '.',
        include: ['overview.md', 'guide/**/*.md', 'development/**/*.md'],
        routeBasePath: '/',
        sidebarPath: './sidebars.ts',
        beforeDefaultRemarkPlugins: [architectureLinks]
      },
      blog: false
    }]
  ],
  themes: [
    ['@easyops-cn/docusaurus-search-local', {
      hashed: true,
      docsRouteBasePath: '/',
      docsDir: '.',
      indexBlog: false
    }]
  ],
  themeConfig: {
    tableOfContents: {minHeadingLevel: 2, maxHeadingLevel: 3},
    colorMode: {respectPrefersColorScheme: true},
    navbar: {
      title: productName,
      items: [
        {type: 'docSidebar', sidebarId: 'guide', label: 'Guide'},
        {href: architectureUrl, label: 'Architecture'},
        {type: 'docSidebar', sidebarId: 'development', label: 'Development'},
        {href: `${repositoryUrl}/releases`, label: 'Releases'},
        {href: repositoryUrl, label: 'GitHub', position: 'right'}
      ]
    },
    footer: {copyright: productName}
  } satisfies Preset.ThemeConfig
}

export default config
