import React, {useEffect, useState, type ReactNode} from 'react';
import clsx from 'clsx';
import useDocusaurusContext from '@docusaurus/useDocusaurusContext';
import useBaseUrl from '@docusaurus/useBaseUrl';
import Layout from '@theme/Layout';
import Heading from '@theme/Heading';
import ThemedImage from '@theme/ThemedImage';
import Link from '@docusaurus/Link';
import Translate, {translate} from '@docusaurus/Translate';

import FeatureShowcase, {type ShowcaseFeature} from '@site/src/components/FeatureShowcase';

import styles from './index.module.css';

type DownloadPlatformKey =
  | 'windows-x86_64'
  | 'windows-aarch64'
  | 'windows-x86_64-portable'
  | 'windows-aarch64-portable'
  | 'linux-x86_64'
  | 'linux-aarch64'
  | 'darwin-x86_64'
  | 'darwin-aarch64';

type DownloadPlatform = {
  key: DownloadPlatformKey;
  href: string;
};

type LatestDownloadManifest = {
  version?: string;
  platforms?: Partial<Record<DownloadPlatformKey, {url?: string}>>;
};

// downloads.json is intentionally separate from latest.json. The latter remains a
// signed Tauri updater bridge for installed pre-GPUI releases.
const latestDownloadManifestUrl = 'https://downloads.nyaterm.app/downloads.json';
const downloadBaseUrl = 'https://downloads.nyaterm.app';

// Fallback for the initial render and older manifests that predate portable targets.
// The application updater itself never uses this unsigned URL derivation.
const fallbackPortableVersion = 'latest';

const portableArchByKey: Partial<Record<DownloadPlatformKey, string>> = {
  'windows-x86_64-portable': 'x64',
  'windows-aarch64-portable': 'arm64',
};

function buildPortableHref(key: DownloadPlatformKey, version: string): string | undefined {
  const arch = portableArchByKey[key];
  if (!arch) {
    return undefined;
  }

  return `${downloadBaseUrl}/releases/v${version}/NyaTerm_${version}_windows_${arch}_portable.zip`;
}
const downloadPlatforms: DownloadPlatform[] = [
  {
    key: 'windows-x86_64',
    href: 'https://nyaterm.app/download/windows-x86_64',
  },
  {
    key: 'windows-aarch64',
    href: 'https://nyaterm.app/download/windows-aarch64',
  },
  {
    key: 'windows-x86_64-portable',
    href: buildPortableHref('windows-x86_64-portable', fallbackPortableVersion) ?? '',
  },
  {
    key: 'windows-aarch64-portable',
    href: buildPortableHref('windows-aarch64-portable', fallbackPortableVersion) ?? '',
  },
  {
    key: 'linux-x86_64',
    href: 'https://nyaterm.app/download/linux-x86_64',
  },
  {
    key: 'linux-aarch64',
    href: 'https://nyaterm.app/download/linux-aarch64',
  },
  {
    key: 'darwin-x86_64',
    href: 'https://nyaterm.app/download/darwin-x86_64',
  },
  {
    key: 'darwin-aarch64',
    href: 'https://nyaterm.app/download/darwin-aarch64',
  },
];

function detectDownloadPlatform(): DownloadPlatform {
  if (typeof navigator === 'undefined') {
    return downloadPlatforms[0];
  }

  const platform = navigator.platform.toLowerCase();
  const userAgent = navigator.userAgent.toLowerCase();

  if (platform.includes('mac') || userAgent.includes('mac os')) {
    return downloadPlatforms.find((item) => item.key === 'darwin-x86_64') ?? downloadPlatforms[0];
  }

  if (platform.includes('linux') || userAgent.includes('linux')) {
    return downloadPlatforms.find((item) => item.key === 'linux-x86_64') ?? downloadPlatforms[0];
  }

  return downloadPlatforms[0];
}

function getDownloadPlatformByKey(key: DownloadPlatformKey, platforms: DownloadPlatform[] = downloadPlatforms) {
  return platforms.find((item) => item.key === key) ?? platforms[0];
}

function isArmArchitecture(architecture: string) {
  return architecture.includes('arm') || architecture.includes('aarch64');
}

function getPlatformKeyFromHints(os: string, architecture: string): DownloadPlatformKey {
  const normalizedOs = os.toLowerCase();
  const normalizedArchitecture = architecture.toLowerCase();
  const isArm = isArmArchitecture(normalizedArchitecture);

  if (normalizedOs.includes('mac')) {
    return isArm ? 'darwin-aarch64' : 'darwin-x86_64';
  }

  if (normalizedOs.includes('linux')) {
    return isArm ? 'linux-aarch64' : 'linux-x86_64';
  }

  if (normalizedOs.includes('win')) {
    return isArm ? 'windows-aarch64' : 'windows-x86_64';
  }

  return 'windows-x86_64';
}

function getDownloadPlatformsFromManifest(manifest: LatestDownloadManifest): DownloadPlatform[] {
  return downloadPlatforms.map((platform) => {
    const manifestHref = manifest.platforms?.[platform.key]?.url;
    if (manifestHref) {
      return {...platform, href: manifestHref};
    }

    if (portableArchByKey[platform.key] && manifest.version) {
      const fallbackHref = buildPortableHref(platform.key, manifest.version);
      return fallbackHref ? {...platform, href: fallbackHref} : platform;
    }

    return platform;
  });
}

function getDownloadPlatformLabel(key: DownloadPlatformKey) {
  switch (key) {
    case 'windows-x86_64':
      return translate({message: 'Windows x86_64'});
    case 'windows-aarch64':
      return translate({message: 'Windows ARM64'});
    case 'windows-x86_64-portable':
      return translate({message: 'Windows x86_64 便携版'});
    case 'windows-aarch64-portable':
      return translate({message: 'Windows ARM64 便携版'});
    case 'linux-x86_64':
      return translate({message: 'Linux x86_64'});
    case 'linux-aarch64':
      return translate({message: 'Linux ARM64'});
    case 'darwin-x86_64':
      return translate({message: 'macOS Intel'});
    case 'darwin-aarch64':
      return translate({message: 'macOS Apple Silicon'});
    default:
      return key;
  }
}

function DownloadButton() {
  const [platforms, setPlatforms] = useState<DownloadPlatform[]>(downloadPlatforms);
  const [platformKey, setPlatformKey] = useState<DownloadPlatformKey>(downloadPlatforms[0].key);
  const platform = getDownloadPlatformByKey(platformKey, platforms);

  useEffect(() => {
    const detectedPlatform = detectDownloadPlatform();
    setPlatformKey(detectedPlatform.key);

    const userAgentData = (
      navigator as Navigator & {
        userAgentData?: {
          platform?: string;
          getHighEntropyValues?: (hints: string[]) => Promise<{architecture?: string; platform?: string}>;
        };
      }
    ).userAgentData;

    const entropyPromise = userAgentData?.getHighEntropyValues?.(['architecture', 'platform']);

    entropyPromise
      ?.then((values) => {
        const detectedOs = values.platform?.toLowerCase() ?? userAgentData?.platform?.toLowerCase() ?? '';
        const architecture = values.architecture?.toLowerCase() ?? '';

        if (detectedOs) {
          setPlatformKey(getPlatformKeyFromHints(detectedOs, architecture));
        }
      })
      .catch(() => {
        // The synchronous detector above is sufficient when high entropy hints are unavailable.
      });
  }, []);

  useEffect(() => {
    const controller = new AbortController();

    fetch(latestDownloadManifestUrl, {signal: controller.signal})
      .then((response) => {
        if (!response.ok) {
          throw new Error(`Failed to fetch latest download manifest: ${response.status}`);
        }

        return response.json() as Promise<LatestDownloadManifest>;
      })
      .then((manifest) => {
        setPlatforms(getDownloadPlatformsFromManifest(manifest));
      })
      .catch((error: unknown) => {
        if (error instanceof DOMException && error.name === 'AbortError') {
          return;
        }

        console.warn('Failed to load latest download manifest.', error);
      });

    return () => controller.abort();
  }, []);

  return (
    <div className={styles.downloadGroup}>
      <a className={clsx('button button--lg', styles.secondaryButton, styles.downloadPrimary)} href={platform.href}>
        <Translate>下载</Translate>
        <span className={styles.downloadPlatform}>{getDownloadPlatformLabel(platform.key)}</span>
      </a>
      <details className={styles.downloadMenu}>
        <summary className={styles.downloadMenuToggle} aria-label={translate({message: '选择下载平台'})}>
          <span />
        </summary>
        <div className={styles.downloadMenuList}>
          {platforms.map((item) => (
            <a key={item.key} className={styles.downloadMenuItem} href={item.href}>
              {getDownloadPlatformLabel(item.key)}
            </a>
          ))}
        </div>
      </details>
    </div>
  );
}

function HomepageHeader() {
  const {siteConfig} = useDocusaurusContext();
  const logoUrl = useBaseUrl('/img/logo.svg');
  const productLight = useBaseUrl('/img/home/product-light.png');
  const productDark = useBaseUrl('/img/home/product-dark.png');

  const badges = [
    translate({message: 'SSH'}),
    translate({message: 'Local Shell'}),
    translate({message: 'Telnet / Serial'}),
    translate({message: 'SFTP'}),
    translate({message: 'WebDAV / S3'}),
  ];

  return (
    <header className={styles.heroBanner}>
      <div className="container">
        <div className={styles.heroInner}>
          <div className={styles.heroCopy}>
            <div className={styles.heroBrandRow}>
              <img src={logoUrl} alt="NyaTerm Logo" className={styles.heroLogo} />
              <div className={styles.heroBrandText}>
                <Heading as="h1" className={styles.heroTitle}>
                  {siteConfig.title}
                </Heading>
              </div>
            </div>

            <p className={styles.heroSubtitle}>
              <Translate>用于 SSH、串口和本地命令行工作的桌面终端客户端。</Translate>
            </p>
            <p className={styles.heroDescription}>
              <Translate>
                NyaTerm 将终端会话、远程文件、认证信息、端口转发和配置备份放在同一个桌面应用中，适合日常开发、服务器维护和设备调试。
              </Translate>
            </p>

            <div className={styles.heroButtons}>
              <Link
                className={clsx('button button--lg', styles.primaryButton)}
                to="/docs/getting-started/quick-start">
                <Translate>快速开始</Translate>
              </Link>
              <DownloadButton />
            </div>
            <p className={styles.heroNotice}>
              <Link to="/docs/getting-started/migration-v2">
                <Translate id="home.migrationV2">1.x 升级到 2.0：便携版与 MSI 请先阅读手动迁移说明</Translate>
              </Link>
            </p>

            <div className={styles.heroBadges}>
              {badges.map((badge) => (
                <span key={badge} className={styles.heroBadge}>
                  {badge}
                </span>
              ))}
            </div>
          </div>

          <div className={styles.heroPreview}>
            <ThemedImage
              sources={{light: productLight, dark: productDark}}
              alt={translate({message: 'NyaTerm 产品截图'})}
              width={1920}
              height={1032}
              loading="lazy"
            />
          </div>
        </div>
      </div>
    </header>
  );
}

function CapabilitySection() {
  const capabilities = [
    {
      tag: 'RDP · VNC',
      title: translate({message: '远程桌面'}),
      description: translate({message: '连接 Windows 主机和提供 RFB 服务的图形桌面，与终端共用标签页、分屏和已保存连接。'}),
      to: '/docs/guide/rdp',
    },
    {
      tag: 'Monitor',
      title: translate({message: '远程主机监控'}),
      description: translate({message: '在 SSH 会话旁查看资源、NVIDIA GPU、Ascend NPU、进程和容器。'}),
      to: '/docs/guide/remote-monitoring',
    },
    {
      tag: 'AI',
      title: translate({message: 'AI 助手'}),
      description: translate({message: '从终端上下文、选中文本或文件操作发起请求，提供 Ask 和 Agent 两种模式。'}),
      to: '/docs/guide/ai-assistant',
    },
    {
      tag: 'Commands',
      title: translate({message: '快捷命令'}),
      description: translate({message: '把常用命令保存成可复用动作，快速发送到当前终端。'}),
      to: '/docs/guide/quick-commands',
    },
    {
      tag: 'NyaScript',
      title: translate({message: '终端自动化'}),
      description: translate({message: '用 NyaScript 调用连接、终端和凭据，运行交互式任务。'}),
      to: '/docs/guide/nyascript',
    },
    {
      tag: 'Translate',
      title: translate({message: '终端内翻译'}),
      description: translate({message: '选中日志、报错或命令说明，用内置的多个翻译引擎直接翻译。'}),
      to: '/docs/guide/translation',
    },
    {
      tag: 'Import',
      title: translate({message: '会话导入'}),
      description: translate({message: '从 Xshell、MobaXterm、WindTerm、SecureCRT、FinalShell 和 Termius 导入已有会话。'}),
      to: '/docs/guide/ssh-connection',
    },
    {
      tag: 'Plugins',
      title: translate({message: '插件与组件'}),
      description: translate({message: '按需安装远程桌面、Android、X11 等原生组件，并支持 WASM 扩展。'}),
      to: '/plugins',
    },
  ];

  return (
    <section className={styles.section}>
      <div className="container">
        <div className={styles.sectionHeading}>
          <Heading as="h2" className={styles.sectionTitle}>
            <Translate>更多功能</Translate>
          </Heading>
          <p className={styles.sectionDescription}>
            <Translate>除了终端、文件和认证，这些功能也在同一个工作区里。</Translate>
          </p>
        </div>

        <div className={styles.capabilityGrid}>
          {capabilities.map((capability) => (
            <Link key={capability.to} className={styles.capabilityCard} to={capability.to}>
              <span className={styles.capabilityTag}>{capability.tag}</span>
              <Heading as="h3" className={styles.capabilityTitle}>
                {capability.title}
              </Heading>
              <p className={styles.capabilityDescription}>{capability.description}</p>
            </Link>
          ))}
        </div>
      </div>
    </section>
  );
}

function AppearanceSection() {
  const coverLight = useBaseUrl('/img/home/cover-light.png');
  const coverDark = useBaseUrl('/img/home/cover-dark.png');
  const title = translate({message: '用背景图定制主窗口氛围'});

  const bullets = [
    translate({message: '使用本地图片作为主窗口的 Background Image'}),
    translate({message: '通过 cover、contain、stretch 和 tile 控制图片铺法'}),
    translate({message: '分别调整 Image Opacity 和 Background Content Opacity'}),
  ];

  return (
    <section className={clsx(styles.section, styles.sectionTinted)}>
      <div className="container">
        <div className={styles.appearance}>
          <div className={styles.appearanceShot}>
            <ThemedImage
              sources={{light: coverLight, dark: coverDark}}
              alt={title}
              width={1920}
              height={1030}
              loading="lazy"
              decoding="async"
            />
          </div>
          <div>
            <span className={styles.sectionEyebrow}>
              <Translate>外观</Translate>
            </span>
            <Heading as="h2" className={styles.appearanceTitle}>
              {title}
            </Heading>
            <p className={styles.sectionDescription}>
              <Translate>主窗口支持本地背景图，可在保留面板可读性的同时营造更个性化的工作区视觉效果。</Translate>
            </p>
            <ul className={styles.appearanceList}>
              {bullets.map((bullet) => (
                <li key={bullet}>{bullet}</li>
              ))}
            </ul>
            <Link className={styles.inlineLink} to="/docs/guide/themes">
              <Translate>查看主题与外观</Translate>
            </Link>
          </div>
        </div>
      </div>
    </section>
  );
}

type FaqItem = {
  question: string;
  answer: ReactNode;
  link: {to: string; label: string};
};

function FaqSection() {
  const items: FaqItem[] = [
    {
      question: translate({message: '不同会话类型的功能有什么区别？'}),
      answer: (
        <Translate>
          SSH 功能最完整，支持 SFTP、OTP、资源监控、代理、跳板机和隧道；本地终端、Telnet 和串口只提供文本终端；RDP 和 VNC 是图形远程桌面，不提供文本终端能力。
        </Translate>
      ),
      link: {to: '/docs/guide/session-types', label: translate({message: '会话类型说明'})},
    },
    {
      question: translate({message: 'RDP、VNC 这些功能需要另外安装吗？'}),
      answer: (
        <Translate>
          内置 RDP、VNC、SPICE、Android 和 X11 Server 等功能由独立的原生组件提供。第一次用到时 NyaTerm 会询问是否下载，也可以提前在应用的“插件”中安装，或者下载离线包后从文件导入。
        </Translate>
      ),
      link: {to: '/plugins', label: translate({message: '查看插件与组件'})},
    },
    {
      question: translate({message: '配置数据保存在哪里？'}),
      answer: (
        <Translate
          values={{
            file: <code>~/.nyaterm/nyaterm.redb</code>,
            directory: <code>data/config/</code>,
          }}>
          {
            '安装模式下主要数据默认保存在 {file}；便携模式使用程序旁 {directory} 下的配置数据。其中包括设置、连接、密钥、OTP、隧道、代理和历史等本地内容。'
          }
        </Translate>
      ),
      link: {to: '/docs/guide/sync-and-backup', label: translate({message: '同步与备份说明'})},
    },
    {
      question: translate({message: '忘记主密码怎么办？'}),
      answer: (
        <Translate>
          目前没有内建的找回主密码流程。无法提供正确密码时，受主密码保护的敏感配置将无法按原方式继续使用，锁屏解锁、云同步和 .nya 配置导入导出也会受影响。
        </Translate>
      ),
      link: {to: '/docs/guide/security', label: translate({message: '安全说明'})},
    },
  ];

  return (
    <section className={styles.section}>
      <div className="container">
        <div className={styles.sectionHeading}>
          <Heading as="h2" className={styles.sectionTitle}>
            <Translate>常见问题</Translate>
          </Heading>
        </div>

        <div className={styles.faqList}>
          {items.map((item) => (
            <details key={item.question} className={styles.faqItem}>
              <summary>{item.question}</summary>
              <p>{item.answer}</p>
              <Link className={styles.inlineLink} to={item.link.to}>
                {item.link.label}
              </Link>
            </details>
          ))}
        </div>

        <p className={styles.faqMore}>
          <Link className={styles.inlineLink} to="/docs/faq">
            <Translate>查看全部常见问题</Translate>
          </Link>
        </p>
      </div>
    </section>
  );
}

function JourneySection() {
  const steps = [
    {
      title: translate({message: '安装并建立第一个连接'}),
      description: translate({message: '了解安装方式、创建连接和进入工作区的基本流程。'}),
      to: '/docs/getting-started/quick-start',
      label: translate({message: '查看快速开始'}),
    },
    {
      title: translate({message: '按功能查阅使用说明'}),
      description: translate({message: '查看 SSH、RDP/VNC、SFTP、终端操作、AI 助手、OTP、代理和云同步的具体用法。'}),
      to: '/docs/',
      label: translate({message: '查看文档'}),
    },
    {
      title: translate({message: '查看版本变化'}),
      description: translate({message: '了解各版本新增功能、行为调整和需要注意的兼容性变化。'}),
      to: '/changelog',
      label: translate({message: '查看更新记录'}),
    },
  ];

  return (
    <section className={clsx(styles.section, styles.sectionTinted)}>
      <div className="container">
        <div className={styles.sectionHeading}>
          <Heading as="h2" className={styles.sectionTitle}>
            <Translate>继续了解 NyaTerm</Translate>
          </Heading>
        </div>

        <div className={styles.journeyGrid}>
          {steps.map((step) => (
            <article key={step.title} className={styles.journeyCard}>
              <Heading as="h3" className={styles.journeyTitle}>
                {step.title}
              </Heading>
              <p className={styles.journeyDescription}>{step.description}</p>
              <Link className={styles.inlineLink} to={step.to}>
                {step.label}
              </Link>
            </article>
          ))}
        </div>
      </div>
    </section>
  );
}

export default function Home(): React.ReactElement {
  const features: ShowcaseFeature[] = [
    {
      id: 'workspace',
      label: translate({message: '工作区'}),
      title: translate({message: '在一个工作区中组织多种会话'}),
      description: translate({message: 'SSH、本地 shell、Telnet、串口、RDP 和 VNC 会话使用同一套标签页与分屏布局，便于同时查看不同主机、设备或任务。'}),
      bullets: [
        translate({message: '用标签页区分不同连接、任务或环境'}),
        translate({message: '在单个标签页内横向或纵向拆分终端区域'}),
        translate({message: '在侧边区域查看会话列表、文件和资源信息'}),
      ],
      lightImage: '/img/home/overview-light.png',
      darkImage: '/img/home/overview-dark.png',
    },
    {
      id: 'terminal',
      label: translate({message: '终端'}),
      title: translate({message: '改进命令输入和输出阅读'}),
      description: translate({message: '终端区域提供搜索、命令历史建议和输出标记，减少在长日志、重复命令和排错信息之间来回查找的成本。'}),
      bullets: [
        translate({message: '根据历史命令提供输入建议'}),
        translate({message: '支持终端内搜索、选中文本搜索和翻译'}),
        translate({message: '可显示时间戳、动作链接和关键词高亮'}),
      ],
      lightImage: '/img/home/terminal-light.png',
      darkImage: '/img/home/terminal-dark.png',
    },
    {
      id: 'files',
      label: translate({message: '文件传输'}),
      title: translate({message: '在终端旁处理远程文件'}),
      description: translate({message: 'SFTP 文件浏览器与终端工作区并列使用，适合查看日志、上传构建产物或调整远程配置文件。'}),
      bullets: [
        translate({message: '支持上传、下载、重命名、移动、删除和属性查看'}),
        translate({message: '传输任务可暂停、继续、取消和失败重试'}),
        translate({message: '本地编辑文件后可自动回传到远端路径'}),
      ],
      lightImage: '/img/home/files-light.png',
      darkImage: '/img/home/files-dark.png',
    },
    {
      id: 'security',
      label: translate({message: '安全与网络'}),
      title: translate({message: '管理连接认证和网络访问方式'}),
      description: translate({message: '围绕 SSH 连接所需的凭据、主机校验、一次性口令、代理和端口转发提供统一配置入口。'}),
      bullets: [
        translate({message: '保存密码、私钥和 known hosts，并使用本地加密存储'}),
        translate({message: '支持 TOTP / HOTP、二维码导入和 SSH 登录自动填充'}),
        translate({message: '配置代理、跳板机、本地转发、远程转发和动态转发'}),
      ],
      lightImage: '/img/home/security-light.png',
      darkImage: '/img/home/security-dark.png',
    },
    {
      id: 'sync',
      label: translate({message: '同步与备份'}),
      title: translate({message: '同步和恢复可移植配置'}),
      description: translate({message: 'NyaTerm 可将连接、凭据配置和常用设置打包为加密快照，用于备份、迁移或在多台设备之间同步。'}),
      bullets: [
        translate({message: '支持 WebDAV 和 S3 兼容存储'}),
        translate({message: '使用主密码保护同步和备份数据'}),
        translate({message: '支持 `.nya` 导入导出，并处理远端与本地版本冲突'}),
      ],
      lightImage: '/img/home/sync-light.png',
      darkImage: '/img/home/sync-dark.png',
    },
  ];

  return (
    <Layout
      title={translate({message: '首页'})}
      description={translate({message: '支持 SSH、RDP、VNC、串口、本地 shell、SFTP 和加密配置同步的原生桌面终端客户端'})}>
      <HomepageHeader />
      <main>
        <FeatureShowcase id="features" heading={translate({message: '功能展示'})} features={features} />
        <CapabilitySection />
        <AppearanceSection />
        <FaqSection />
        <JourneySection />
      </main>
    </Layout>
  );
}
