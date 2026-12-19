import type {SidebarsConfig} from '@docusaurus/plugin-content-docs';

const sidebars: SidebarsConfig = {
  docs: [
    'intro',
    {
      type: 'category',
      label: '快速开始',
      items: [
        'getting-started/installation',
        'getting-started/migration-v2',
        'getting-started/quick-start',
      ],
    },
    {
      type: 'category',
      label: '连接与会话',
      items: [
        'guide/session-types',
        'guide/ssh-connection',
        'guide/rdp',
        'guide/vnc',
        'guide/tunnels-and-proxy',
      ],
    },
    {
      type: 'category',
      label: '终端与工作区',
      items: [
        'guide/layout-and-workspace',
        'guide/terminal',
        'guide/file-transfer',
        'guide/remote-monitoring',
        'guide/themes',
        'guide/keyboard-shortcuts',
      ],
    },
    {
      type: 'category',
      label: '效率与自动化',
      items: [
        'guide/quick-commands',
        'guide/nyascript',
        'guide/ai-assistant',
        'guide/translation',
      ],
    },
    {
      type: 'category',
      label: '安全与同步',
      items: [
        'guide/otp-and-auth',
        'guide/security',
        'guide/sync-and-backup',
      ],
    },
    {
      type: 'category',
      label: '开发文档',
      items: [
        'development/architecture',
        'development/setup',
        'development/frontend',
        'development/backend',
        'development/contributing',
      ],
    },
    'faq',
    'sponsor',
  ],
};

export default sidebars;
