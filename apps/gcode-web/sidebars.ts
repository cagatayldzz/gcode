import type {SidebarsConfig} from '@docusaurus/plugin-content-docs'

const sidebars: SidebarsConfig = {
  guide: [
    {
      type: 'category',
      label: 'Start',
      items: ['guide/index', 'guide/platforms', 'overview']
    },
    {
      type: 'category',
      label: 'Workspace',
      items: ['guide/projects', 'guide/project-folder', 'guide/editor', 'guide/search']
    },
    {
      type: 'category',
      label: 'Assistants',
      items: ['guide/assistants']
    },
    {
      type: 'category',
      label: 'Terminals',
      items: ['guide/terminals', 'guide/devices']
    },
    {
      type: 'category',
      label: 'Git',
      items: ['guide/git-changes', 'guide/git-history', 'guide/git-branches', 'guide/inbox']
    },
    {
      type: 'category',
      label: 'Configure',
      items: ['guide/accounts', 'guide/settings', 'guide/shortcuts', 'guide/extensions']
    },
    {
      type: 'category',
      label: 'Help',
      items: ['guide/privacy', 'guide/troubleshooting']
    },
  ],
  development: [
    {
      type: 'category',
      label: 'Development',
      items: ['development/index', 'development/conventions', 'development/testing', 'development/performance', 'development/releases']
    },
  ],
}

export default sidebars
