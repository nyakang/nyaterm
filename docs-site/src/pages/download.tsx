import React, {useState, type ReactNode} from 'react';
import clsx from 'clsx';
import Layout from '@theme/Layout';
import Heading from '@theme/Heading';
import Link from '@docusaurus/Link';
import Translate, {translate} from '@docusaurus/Translate';
import useBaseUrl from '@docusaurus/useBaseUrl';
import useIsBrowser from '@docusaurus/useIsBrowser';

import PageHero from '@site/src/components/PageHero';
import {
  getPackageLabel,
  latestReleaseUrl,
  releasesUrl,
  useDetectedPlatform,
  useLatestRelease,
  type LatestRelease,
  type LinuxPackageKey,
  type PackageKey,
  type Remote,
} from '@site/src/components/Download/release';

import styles from './download.module.css';

type PackageRow = {
  key: PackageKey | LinuxPackageKey;
  extension: string;
  kind: string;
  arch: string;
};

type Platform = {
  name: string;
  icon: string;
  keyPrefix: string;
  rows: PackageRow[];
  notes: ReactNode[];
  warning?: ReactNode;
};

function Command({children}: {children: string}) {
  const [copied, setCopied] = useState(false);

  const copy = () => {
    navigator.clipboard?.writeText(children).then(
      () => {
        setCopied(true);
        window.setTimeout(() => setCopied(false), 1600);
      },
      () => {},
    );
  };

  return (
    <span className={styles.command}>
      <code>{children}</code>
      <button type="button" className={styles.copy} onClick={copy}>
        {copied ? <Translate>已复制</Translate> : <Translate>复制</Translate>}
      </button>
    </span>
  );
}

function HeroActions({release}: {release: Remote<LatestRelease>}) {
  const platformKey = useDetectedPlatform();
  const data = release.status === 'ready' ? release.data : undefined;

  return (
    <>
      <a
        className={clsx('button button--lg', styles.downloadButton)}
        href={data?.packages[platformKey] ?? latestReleaseUrl}>
        <Translate values={{platform: getPackageLabel(platformKey)}}>{'下载 {platform}'}</Translate>
      </a>

      <p className={styles.meta}>
        {data && <strong>v{data.version}</strong>}
        {data?.date && <span>{data.date}</span>}
        <Link to="/changelog">
          <Translate>更新日志</Translate>
        </Link>
        {data && <Link to={data.checksumsUrl}>SHA256SUMS</Link>}
        <Link to={releasesUrl}>
          <Translate>历史版本</Translate>
        </Link>
      </p>

      {release.status === 'failed' && (
        <p className={styles.notice}>
          <Translate>暂时无法读取最新版本，本页的下载链接会打开 GitHub Releases。</Translate>
        </p>
      )}
    </>
  );
}

function PlatformCard({
  platform,
  release,
  current,
}: {
  platform: Platform;
  release: Remote<LatestRelease>;
  current: boolean;
}) {
  const packages = release.status === 'ready' ? release.data.packages : undefined;
  const rows = packages ? platform.rows.filter((row) => packages[row.key]) : platform.rows;

  return (
    <article className={clsx(styles.card, current && styles.cardCurrent)}>
      <header className={styles.cardHead}>
        <span className={styles.osIcon}>
          <img src={useBaseUrl(platform.icon)} alt="" width={22} height={22} />
        </span>
        <Heading as="h2" className={styles.cardTitle}>
          {platform.name}
        </Heading>
        {current && (
          <span className={styles.currentBadge}>
            <Translate>当前系统</Translate>
          </span>
        )}
      </header>

      <ul className={styles.rows}>
        {rows.map((row) => (
          <li key={row.key}>
            <a className={styles.row} href={packages?.[row.key] ?? latestReleaseUrl}>
              <code className={styles.extension}>{row.extension}</code>
              <span className={styles.kind}>{row.kind}</span>
              <span className={styles.arch}>{row.arch}</span>
            </a>
          </li>
        ))}
      </ul>

      <ul className={styles.notes}>
        {platform.notes.map((note, index) => (
          <li key={index}>{note}</li>
        ))}
      </ul>

      {platform.warning && <p className={styles.warning}>{platform.warning}</p>}
    </article>
  );
}

export default function Download(): React.ReactElement {
  const release = useLatestRelease();
  const detectedKey = useDetectedPlatform();
  // The detected platform is only known in the browser; the server render marks none.
  const platformKey = useIsBrowser() ? detectedKey : undefined;

  const installer = translate({message: '安装程序'});
  const msi = translate({message: 'MSI 安装包'});
  const portable = translate({message: '便携版'});
  const diskImage = translate({message: '磁盘映像'});
  const deb = translate({message: 'Debian 包'});
  const rpm = translate({message: 'RPM 包'});

  const platforms: Platform[] = [
    {
      name: 'Windows',
      icon: '/img/os/windows.svg',
      keyPrefix: 'windows',
      rows: [
        {key: 'windows-x86_64', extension: '.exe', kind: installer, arch: 'x64'},
        {key: 'windows-aarch64', extension: '.exe', kind: installer, arch: 'ARM64'},
        {key: 'windows-x86_64-msi', extension: '.msi', kind: msi, arch: 'x64'},
        {key: 'windows-aarch64-msi', extension: '.msi', kind: msi, arch: 'ARM64'},
        {key: 'windows-x86_64-portable', extension: '.zip', kind: portable, arch: 'x64'},
        {key: 'windows-aarch64-portable', extension: '.zip', kind: portable, arch: 'ARM64'},
      ],
      notes: [
        <Translate key="portable" values={{data: <code>data/</code>}}>
          {'Windows 10 / 11。便携版的数据保存在程序旁的 {data} 目录。'}
        </Translate>,
        <Translate
          key="migration"
          values={{
            guide: (
              <Link to="/docs/getting-started/migration-v2">
                <Translate>2.0 迁移指南</Translate>
              </Link>
            ),
          }}>
          {'从 1.x 升级前，请先阅读 {guide}。'}
        </Translate>,
      ],
    },
    {
      name: 'macOS',
      icon: '/img/os/apple.svg',
      keyPrefix: 'darwin',
      rows: [
        {key: 'darwin-aarch64', extension: '.dmg', kind: diskImage, arch: 'Apple Silicon'},
        {key: 'darwin-x86_64', extension: '.dmg', kind: diskImage, arch: 'Intel'},
      ],
      notes: [
        <Translate key="homebrew" values={{command: <Command>brew install nyakang/nyaterm/nyaterm</Command>}}>
          {'macOS 12 及以上。也可以用 Homebrew 安装：{command}'}
        </Translate>,
      ],
      warning: (
        <Translate values={{command: <Command>sudo xattr -cr /Applications/NyaTerm.app</Command>}}>
          {'应用尚未使用 Apple 开发者证书签名。如果系统提示已损坏或无法打开，请执行 {command}'}
        </Translate>
      ),
    },
    {
      name: 'Linux',
      icon: '/img/os/linux.svg',
      keyPrefix: 'linux',
      rows: [
        {key: 'linux-x86_64', extension: '.AppImage', kind: 'AppImage', arch: 'x64'},
        {key: 'linux-aarch64', extension: '.AppImage', kind: 'AppImage', arch: 'ARM64'},
        {key: 'linux-x86_64-deb', extension: '.deb', kind: deb, arch: 'x64'},
        {key: 'linux-aarch64-deb', extension: '.deb', kind: deb, arch: 'ARM64'},
        {key: 'linux-x86_64-rpm', extension: '.rpm', kind: rpm, arch: 'x64'},
        {key: 'linux-aarch64-rpm', extension: '.rpm', kind: rpm, arch: 'ARM64'},
      ],
      notes: [
        <Translate key="requirements">需要 glibc 2.35 及以上、可用的 Vulkan 驱动，以及 X11 或 Wayland 会话。</Translate>,
        <Translate
          key="alternatives"
          values={{
            compat: (
              <Link to={latestReleaseUrl}>
                <Translate>glibc 2.31 兼容包</Translate>
              </Link>
            ),
            aur: (
              <Link to="https://aur.archlinux.org/packages/nyaterm-bin">
                <code>nyaterm-bin</code>
              </Link>
            ),
          }}>
          {'Ubuntu 20.04 请使用 {compat}；Arch Linux 可以从 AUR 安装 {aur}。'}
        </Translate>,
      ],
    },
  ];

  return (
    <Layout
      title={translate({message: '下载'})}
      description={translate({message: '下载适用于 Windows、macOS 和 Linux 的 NyaTerm 安装包'})}>
      <PageHero
        title={<Translate>下载 NyaTerm</Translate>}
        actions={<HeroActions release={release} />}>
        <Translate>适用于 Windows、macOS 和 Linux。</Translate>
      </PageHero>

      <main className={clsx('container', styles.page)}>
        <div className={styles.grid}>
          {platforms.map((platform) => (
            <PlatformCard
              key={platform.name}
              platform={platform}
              release={release}
              current={platformKey?.startsWith(platform.keyPrefix) ?? false}
            />
          ))}
        </div>

        <p className={styles.footnote}>
          <Translate
            values={{
              guide: (
                <Link to="/docs/getting-started/installation">
                  <Translate>安装指南</Translate>
                </Link>
              ),
              plugins: (
                <Link to="/plugins">
                  <Translate>插件与组件</Translate>
                </Link>
              ),
            }}>
            {'安装步骤见 {guide}。RDP、VNC、SPICE、Android 等原生组件不在安装包内，首次使用时按需安装，详见 {plugins}。'}
          </Translate>
        </p>
      </main>
    </Layout>
  );
}
