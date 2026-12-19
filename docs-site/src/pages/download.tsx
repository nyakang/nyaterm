import React, {type ReactNode} from 'react';
import clsx from 'clsx';
import Layout from '@theme/Layout';
import Heading from '@theme/Heading';
import Link from '@docusaurus/Link';
import Translate, {translate} from '@docusaurus/Translate';

import PageHero from '@site/src/components/PageHero';
import {
  getPackageLabel,
  releasesUrl,
  useDetectedPlatform,
  useLatestRelease,
  type LatestRelease,
  type PackageKey,
  type Remote,
} from '@site/src/components/Download/release';

import styles from './download.module.css';

type PackageRow = {
  key: PackageKey;
  kind: string;
  arch: string;
};

type PlatformGroup = {
  name: string;
  requirement: string;
  rows: PackageRow[];
  notes: ReactNode[];
};

function fileName(url: string): string {
  return url.slice(url.lastIndexOf('/') + 1);
}

function Checksum({value}: {value?: string}) {
  if (!value) {
    return null;
  }

  return (
    <p className={styles.checksum}>
      <span>SHA-256</span>
      <code>{value}</code>
    </p>
  );
}

function Recommended({release}: {release: Remote<LatestRelease>}) {
  const platformKey = useDetectedPlatform();
  const data = release.status === 'ready' ? release.data : undefined;
  const item = data?.packages[platformKey];

  return (
    <section className="container">
      <div className={styles.recommended}>
        <div className={styles.recommendedInfo}>
          <span className={styles.recommendedLabel}>
            <Translate>为你的系统推荐</Translate>
          </span>
          <Heading as="h2" className={styles.recommendedTitle}>
            {getPackageLabel(platformKey)}
          </Heading>

          {release.status === 'loading' && (
            <p className={styles.recommendedMeta}>
              <Translate>正在读取最新版本…</Translate>
            </p>
          )}
          {release.status === 'failed' && (
            <p className={styles.recommendedMeta}>
              <Translate>暂时无法读取最新版本信息，请前往 GitHub Releases 下载安装包。</Translate>
            </p>
          )}
          {data && (
            <p className={styles.recommendedMeta}>
              <Translate values={{version: data.version}}>{'版本 {version}'}</Translate>
              {data.date && (
                <>
                  {' · '}
                  <Translate values={{date: data.date}}>{'发布于 {date}'}</Translate>
                </>
              )}
              {' · '}
              <Link to="/changelog">
                <Translate>更新日志</Translate>
              </Link>
            </p>
          )}
          {data && !item && (
            <p className={styles.recommendedMeta}>
              <Translate>这个版本没有适用于该系统的安装包，请在下方选择其他安装包。</Translate>
            </p>
          )}
          {item && (
            <>
              <p className={styles.fileName}>{fileName(item.url)}</p>
              <Checksum value={item.sha256} />
            </>
          )}
        </div>

        <div className={styles.recommendedAction}>
          {item && (
            <a className={clsx('button button--lg', styles.downloadButton)} href={item.url}>
              <Translate>下载</Translate>
            </a>
          )}
          {release.status === 'failed' && (
            <Link className={clsx('button button--lg', styles.downloadButton)} to={releasesUrl}>
              GitHub Releases
            </Link>
          )}
          {data && (
            <p className={styles.recommendedHint}>
              <Translate>检测结果不符？请在下方选择其他安装包。</Translate>
            </p>
          )}
        </div>
      </div>
    </section>
  );
}

function PackageGroup({group, release}: {group: PlatformGroup; release: Remote<LatestRelease>}) {
  const packages = release.status === 'ready' ? release.data.packages : undefined;
  const rows = packages ? group.rows.filter((row) => packages[row.key]) : group.rows;

  return (
    <article className={styles.group}>
      <div className={styles.groupHead}>
        <Heading as="h3" className={styles.groupTitle}>
          {group.name}
        </Heading>
        <span className={styles.requirement}>{group.requirement}</span>
      </div>

      <ul className={styles.rows}>
        {rows.map((row) => {
          const item = packages?.[row.key];
          return (
            <li key={row.key} className={styles.row}>
              <div className={styles.rowMain}>
                <p className={styles.rowTitle}>
                  {row.kind}
                  <span className={styles.arch}>{row.arch}</span>
                </p>
                {item && (
                  <>
                    <p className={styles.fileName}>{fileName(item.url)}</p>
                    <Checksum value={item.sha256} />
                  </>
                )}
              </div>
              {item && (
                <a className={styles.rowAction} href={item.url}>
                  <Translate>下载</Translate>
                </a>
              )}
            </li>
          );
        })}
      </ul>

      <ul className={styles.notes}>
        {group.notes.map((note, index) => (
          <li key={index}>{note}</li>
        ))}
      </ul>
    </article>
  );
}

export default function Download(): React.ReactElement {
  const release = useLatestRelease();

  const installer = translate({message: '安装程序'});
  const msi = translate({message: 'MSI 安装包'});
  const portable = translate({message: '便携版'});
  const diskImage = translate({message: '磁盘映像'});

  const groups: PlatformGroup[] = [
    {
      name: 'Windows',
      requirement: translate({message: 'Windows 10 / 11，x64 或 ARM64'}),
      rows: [
        {key: 'windows-x86_64', kind: installer, arch: 'x64'},
        {key: 'windows-aarch64', kind: installer, arch: 'ARM64'},
        {key: 'windows-x86_64-msi', kind: msi, arch: 'x64'},
        {key: 'windows-aarch64-msi', kind: msi, arch: 'ARM64'},
        {key: 'windows-x86_64-portable', kind: portable, arch: 'x64'},
        {key: 'windows-aarch64-portable', kind: portable, arch: 'ARM64'},
      ],
      notes: [
        <Translate key="portable" values={{exe: <code>NyaTerm.exe</code>, data: <code>data/</code>}}>
          {'便携版解压后运行 {exe}，数据保存在程序旁的 {data} 目录。'}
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
          {'从 1.x 升级时，便携版和旧 MSI 需要手动迁移，请先阅读 {guide}。'}
        </Translate>,
      ],
    },
    {
      name: 'macOS',
      requirement: translate({message: 'macOS 12 及以上，Intel 或 Apple Silicon'}),
      rows: [
        {key: 'darwin-aarch64', kind: diskImage, arch: 'Apple Silicon'},
        {key: 'darwin-x86_64', kind: diskImage, arch: 'Intel'},
      ],
      notes: [
        <Translate key="homebrew" values={{command: <code>brew install nyakang/nyaterm/nyaterm</code>}}>
          {'也可以通过 Homebrew 安装：{command}'}
        </Translate>,
        <Translate key="quarantine" values={{command: <code>sudo xattr -cr /Applications/NyaTerm.app</code>}}>
          {
            'NyaTerm 目前还没有使用 Apple Developer 证书签名。如果系统提示应用已损坏或无法打开，可以移除 quarantine 属性后再打开：{command}'
          }
        </Translate>,
      ],
    },
    {
      name: 'Linux',
      requirement: translate({message: 'x64 或 ARM64，Ubuntu 20.04+、Fedora 36+、Arch Linux 等'}),
      rows: [
        {key: 'linux-x86_64', kind: 'AppImage', arch: 'x64'},
        {key: 'linux-aarch64', kind: 'AppImage', arch: 'ARM64'},
      ],
      notes: [
        <Translate
          key="vulkan"
          values={{vulkan: <code>libvulkan1</code>, mesa: <code>mesa-vulkan-drivers</code>}}>
          {'需要可用的 Vulkan 驱动（例如 {vulkan} 和 {mesa}），以及 X11 或 Wayland 会话。'}
        </Translate>,
        <Translate
          key="packages"
          values={{
            deb: <code>.deb</code>,
            rpm: <code>.rpm</code>,
            releases: <Link to={releasesUrl}>GitHub Releases</Link>,
          }}>
          {'{deb} 和 {rpm} 安装包在 {releases} 提供。'}
        </Translate>,
      ],
    },
  ];

  const more = [
    {
      title: translate({message: '历史版本与其他格式'}),
      description: translate({message: 'GitHub Releases 提供全部历史版本，以及 .deb、.rpm、.app.tar.gz 等其他格式。'}),
      to: releasesUrl,
      label: 'GitHub Releases',
    },
    {
      title: translate({message: '安装说明'}),
      description: translate({message: '系统要求、图形环境和各平台的安装步骤。'}),
      to: '/docs/getting-started/installation',
      label: translate({message: '查看安装指南'}),
    },
    {
      title: translate({message: '原生组件'}),
      description: translate({
        message: '主安装包不包含 RDP、VNC、SPICE、Android 等原生组件，它们在第一次用到时按需安装。',
      }),
      to: '/plugins',
      label: translate({message: '查看插件与组件'}),
    },
  ];

  return (
    <Layout
      title={translate({message: '下载'})}
      description={translate({message: '下载适用于 Windows、macOS 和 Linux 的 NyaTerm 安装包，并核对 SHA-256 校验值'})}>
      <PageHero eyebrow="Download" title={<Translate>下载 NyaTerm</Translate>}>
        <Translate>NyaTerm 提供 Windows、macOS 和 Linux 安装包。这里列出最新版本的全部安装包及校验值。</Translate>
      </PageHero>

      <main className={styles.page}>
        <Recommended release={release} />

        <section className="container">
          <div className={styles.sectionHead}>
            <Heading as="h2" className={styles.sectionTitle}>
              <Translate>全部安装包</Translate>
            </Heading>
            <p className={styles.sectionLead}>
              <Translate>下载后可以比对文件的 SHA-256，确认它完整且未被改动。</Translate>
            </p>
          </div>

          {release.status === 'failed' && (
            <p className={styles.state}>
              <Translate values={{releases: <Link to={releasesUrl}>GitHub Releases</Link>}}>
                {'暂时无法读取最新版本的下载地址。全部安装包都可以在 {releases} 找到。'}
              </Translate>
            </p>
          )}

          <div className={styles.groups}>
            {groups.map((group) => (
              <PackageGroup key={group.name} group={group} release={release} />
            ))}
          </div>
        </section>

        <section className="container">
          <div className={styles.sectionHead}>
            <Heading as="h2" className={styles.sectionTitle}>
              <Translate>更多</Translate>
            </Heading>
          </div>

          <div className={styles.moreGrid}>
            {more.map((entry) => (
              <article key={entry.to} className={styles.moreCard}>
                <Heading as="h3" className={styles.moreTitle}>
                  {entry.title}
                </Heading>
                <p className={styles.moreBody}>{entry.description}</p>
                <Link className={styles.moreLink} to={entry.to}>
                  {entry.label}
                </Link>
              </article>
            ))}
          </div>
        </section>
      </main>
    </Layout>
  );
}
