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

export default defineConfig({
  title: productName,
  description: 'A native macOS workspace for code, terminals, Git, and AI agents.',
  lang: 'en',
  // Keep page and asset URLs valid when GitHub Pages serves the site under a repository prefix.
  base: `${(process.env.DOCS_BASE ?? '/').replace(/\/$/, '')}/`,
  cleanUrls: true,
  outDir: 'dist',
  vite: {
    // Keep the linked architecture pages at /architecture/ during both builds and local development.
    resolve: { preserveSymlinks: true, dedupe: ['vue'] },
    server: { fs: { allow: [repositoryRoot] } }
  },
  markdown: {
    config(md) {
      const renderLink = md.renderer.rules.link_open!
      md.renderer.rules.link_open = (tokens, index, options, env, renderer) => {
        // Cross-directory Markdown links point to the tracked files when read on GitHub.
        const token = tokens[index]
        const href = token.attrGet('href')
        if (href?.startsWith('../apps/gcode-web/')) {
          token.attrSet('href', href.replace('../apps/gcode-web/', '/'))
        } else if (href?.startsWith('../../../docs/')) {
          token.attrSet('href', href.replace('../../../docs/', '/architecture/'))
        }
        return renderLink(tokens, index, options, env, renderer)
      }
    }
  },
  themeConfig: {
    downloadUrl: `${repositoryUrl}/releases/latest`,
    footer: { message: productName },
    nav: [
      { text: 'Guide', link: '/guide/', activeMatch: '^/(guide/|overview)' },
      { text: 'Architecture', link: '/architecture/', activeMatch: '^/architecture/' },
      { text: 'Development', link: '/development/', activeMatch: '^/development/' },
      { text: 'Releases', link: `${repositoryUrl}/releases` }
    ],
    // Keep separate tables of contents for the user guide, architecture, and contributor docs.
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
      '/architecture/': [
        {
          text: 'Architecture',
          items: [
            { text: 'Overview', link: '/architecture/' },
            { text: 'Code map', link: '/architecture/code-map' },
            { text: 'Window layout', link: '/architecture/window-layout' },
            { text: 'Workspace & state', link: '/architecture/workspace' }
          ]
        },
        {
          text: 'Subsystems',
          items: [
            { text: 'Terminals', link: '/architecture/terminal' },
            { text: 'Git', link: '/architecture/git' },
            { text: 'Editor & performance', link: '/architecture/editor' },
            { text: 'Hosting & accounts', link: '/architecture/hosting' },
            { text: 'Commit messages', link: '/architecture/commit-messages' },
            { text: 'Updates', link: '/architecture/updates' },
            { text: 'Extensions', link: '/architecture/extensions' },
            { text: 'Persistence', link: '/architecture/persistence' }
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
