// Build the website and its documentation from the same VitePress configuration.
import { execFileSync } from 'node:child_process'
import { fileURLToPath } from 'node:url'
import { defineConfig } from 'vitepress'

const repositoryRoot = fileURLToPath(new URL('../../../', import.meta.url))
// Read the site title from the same product metadata as the desktop build.
const productName = execFileSync('bash', ['scripts/product.sh', 'name'], {
  cwd: repositoryRoot,
  encoding: 'utf8'
}).trim()
const repositoryUrl = 'https://github.com/cagatayldzz/gcode'
const architectureUrl = `${repositoryUrl}/blob/main/docs/`

export default defineConfig({
  title: productName,
  description: 'A native macOS workspace for code, terminals, Git, and AI agents.',
  lang: 'en',
  // Keep page and asset URLs valid when GitHub Pages serves the site under a repository prefix.
  base: `${(process.env.DOCS_BASE ?? '/').replace(/\/$/, '')}/`,
  cleanUrls: true,
  outDir: 'dist',
  vite: {
    resolve: { dedupe: ['vue'] },
    server: { fs: { allow: [repositoryRoot] } }
  },
  markdown: {
    config(md) {
      const renderLink = md.renderer.rules.link_open!
      md.renderer.rules.link_open = (tokens, index, options, env, renderer) => {
        // Keep relative links valid on GitHub and send website readers to the repository's architecture docs.
        const token = tokens[index]
        const href = token.attrGet('href')
        const architectureLink = href?.match(/^(?:\.\.\/){2,3}docs\/(.+)$/)
        if (architectureLink) {
          token.attrSet('href', architectureUrl + architectureLink[1])
        }
        return renderLink(tokens, index, options, env, renderer)
      }
    }
  },
  themeConfig: {
    downloadUrl: `${repositoryUrl}/releases/latest`,
    architectureUrl: `${architectureUrl}index.md`,
    footer: { message: productName },
    nav: [
      { text: 'Guide', link: '/guide/', activeMatch: '^/(guide/|overview)' },
      { text: 'Architecture', link: `${architectureUrl}index.md` },
      { text: 'Development', link: '/development/', activeMatch: '^/development/' },
      { text: 'Releases', link: `${repositoryUrl}/releases` }
    ],
    // Keep separate tables of contents for the user guide and contributor docs.
    sidebar: {
      '/guide/': [
        {
          text: 'Start',
          items: [
            { text: 'Getting started', link: '/guide/' },
            { text: 'Documentation overview', link: '/overview' }
          ]
        },
        {
          text: 'Workspace',
          items: [
            { text: 'Projects', link: '/guide/projects' },
            { text: 'The project folder', link: '/guide/project-folder' },
            { text: 'Explorer & editor', link: '/guide/editor' },
            { text: 'Search & navigation', link: '/guide/search' }
          ]
        },
        {
          text: 'Terminals',
          items: [
            { text: 'Terminals', link: '/guide/terminals' },
            { text: 'AI agents', link: '/guide/agents' },
            { text: 'Issues', link: '/guide/issues' }
          ]
        },
        {
          text: 'Git',
          items: [
            { text: 'Changes & commits', link: '/guide/git-changes' },
            { text: 'History', link: '/guide/git-history' },
            { text: 'Branches, sync & merging', link: '/guide/git-branches' }
          ]
        },
        {
          text: 'Configure',
          items: [
            { text: 'Accounts', link: '/guide/accounts' },
            { text: 'Settings', link: '/guide/settings' },
            { text: 'Keyboard shortcuts', link: '/guide/shortcuts' }
          ]
        }
      ],
      '/development/': [
        {
          text: 'Development',
          items: [
            { text: 'Setup & commands', link: '/development/' },
            { text: 'Conventions', link: '/development/conventions' },
            { text: 'Testing', link: '/development/testing' },
            { text: 'Performance', link: '/development/performance' },
            { text: 'Releases & CI', link: '/development/releases' }
          ]
        }
      ]
    },
    outline: { level: [2, 3] },
    search: { provider: 'local' },
    socialLinks: [{ icon: 'github', link: repositoryUrl }]
  }
})
