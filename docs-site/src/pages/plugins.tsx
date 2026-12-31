import React, {type ReactNode, useEffect, useRef, useState} from 'react';
import clsx from 'clsx';
import Layout from '@theme/Layout';
import Heading from '@theme/Heading';
import Link from '@docusaurus/Link';
import Translate, {translate} from '@docusaurus/Translate';
import useBaseUrl from '@docusaurus/useBaseUrl';

import PageHero from '@site/src/components/PageHero';

import styles from './plugins.module.css';

const downloadOrigin = 'https://downloads.nyaterm.app';
const nativeIndexUrls = [
  `${downloadOrigin}/native/v1/index.json`,
  `${downloadOrigin}/native/v1/x11/index.json`,
  `${downloadOrigin}/native/v1/browser/index.json`,
  `${downloadOrigin}/native/v1/mtp/index.json`,
];
const extensionCatalogUrl =
  'https://raw.githubusercontent.com/nyakang/nyaterm-plugins/main/public/v2/plugins.json';
const pluginRepositoryUrl = 'https://github.com/nyakang/nyaterm-plugins';

type Platform = 'Windows' | 'macOS' | 'Linux';

const allPlatforms: Platform[] = ['Windows', 'macOS', 'Linux'];

type NativeComponent = {
  id: string;
  name: string;
  category: string;
  description: string;
  note?: string;
  platforms: Platform[];
  doc?: {to: string; label: string};
};

type NativePackage = {
  target: string;
  runtime: string;
  size: number;
  url: string;
};

type NativeLatest = {
  version: string;
  hostVersion: string;
  packages: NativePackage[];
};

type Remote<T> = {status: 'loading'} | {status: 'failed'} | {status: 'ready'; data: T};

type ExtensionListing = {
  id: string;
  name: string;
  description: string;
  publisher: string;
  version: string;
  capabilities: string[];
};

type Selection =
  | {kind: 'component'; component: NativeComponent}
  | {kind: 'extension'; extension: ExtensionListing};

function compareVersions(left: string, right: string): number {
  const a = left.split('.').map(Number);
  const b = right.split('.').map(Number);
  for (let index = 0; index < Math.max(a.length, b.length); index++) {
    const difference = (a[index] ?? 0) - (b[index] ?? 0);
    if (difference !== 0) {
      return difference;
    }
  }
  return 0;
}

// The indexes are fetched without verifying their signature, which only the
// application can do. Entries are therefore reduced to display values, and
// package links are kept only when they point at the official download host.
function collectLatest(documents: unknown[]): Record<string, NativeLatest> {
  const latest: Record<string, NativeLatest> = {};

  for (const document of documents) {
    const inner = (document as {index?: unknown} | null)?.index;
    if (typeof inner !== 'string') {
      continue;
    }

    const releases = (JSON.parse(inner) as {releases?: unknown}).releases;
    if (!Array.isArray(releases)) {
      continue;
    }

    for (const entry of releases as Record<string, unknown>[]) {
      const {component, version, target, runtime, size, url, host_version: hostVersion} = entry ?? {};
      if (
        typeof component !== 'string' ||
        typeof version !== 'string' ||
        !/^\d+\.\d+\.\d+$/.test(version) ||
        typeof target !== 'string' ||
        typeof size !== 'number' ||
        typeof url !== 'string' ||
        !url.startsWith(`${downloadOrigin}/`)
      ) {
        continue;
      }

      const current = latest[component];
      const order = current ? compareVersions(version, current.version) : 1;
      if (order < 0) {
        continue;
      }

      const next: NativeLatest =
        current && order === 0
          ? current
          : {version, hostVersion: typeof hostVersion === 'string' ? hostVersion : '', packages: []};
      next.packages.push({target, runtime: typeof runtime === 'string' ? runtime : '', size, url});
      latest[component] = next;
    }
  }

  return latest;
}

function collectExtensions(document: unknown): ExtensionListing[] {
  const extensions = (document as {extensions?: unknown} | null)?.extensions;
  if (!Array.isArray(extensions)) {
    throw new Error('Extension catalog has no extensions array');
  }

  const listings: ExtensionListing[] = [];
  for (const entry of extensions as Record<string, unknown>[]) {
    const {id, name, description, publisher, releases} = entry ?? {};
    if (typeof id !== 'string' || typeof name !== 'string' || !Array.isArray(releases)) {
      continue;
    }

    const newest = (releases as Record<string, unknown>[])
      .filter((release) => typeof release?.version === 'string' && /^\d+\.\d+\.\d+$/.test(release.version))
      .sort((left, right) => compareVersions(right.version as string, left.version as string))[0];
    if (!newest) {
      continue;
    }

    listings.push({
      id,
      name,
      description: typeof description === 'string' ? description : '',
      publisher: typeof publisher === 'string' ? publisher : '',
      version: newest.version as string,
      capabilities: Array.isArray(newest.capabilities)
        ? newest.capabilities.filter((capability): capability is string => typeof capability === 'string')
        : [],
    });
  }

  return listings;
}

function useRemote<T>(urls: string[], collect: (documents: unknown[]) => T): Remote<T> {
  const [state, setState] = useState<Remote<T>>({status: 'loading'});

  useEffect(() => {
    const controller = new AbortController();

    Promise.all(
      urls.map((url) =>
        fetch(url, {signal: controller.signal}).then((response) => {
          if (!response.ok) {
            throw new Error(`${url}: ${response.status}`);
          }
          return response.json() as Promise<unknown>;
        }),
      ),
    )
      .then((documents) => setState({status: 'ready', data: collect(documents)}))
      .catch((error: unknown) => {
        if (!(error instanceof DOMException && error.name === 'AbortError')) {
          console.warn('Failed to load plugin metadata.', error);
          setState({status: 'failed'});
        }
      });

    return () => controller.abort();
    // The URL lists and collectors are module constants.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  return state;
}

function formatSize(bytes: number): string {
  const megabytes = bytes / (1024 * 1024);
  return megabytes >= 1 ? `${megabytes.toFixed(1)} MB` : `${Math.max(1, Math.round(bytes / 1024))} KB`;
}

function platformOf(target: string): Platform | undefined {
  if (target.includes('windows')) {
    return 'Windows';
  }
  if (target.includes('apple')) {
    return 'macOS';
  }
  return target.includes('linux') ? 'Linux' : undefined;
}

function supportedPlatforms(component: NativeComponent, latest: NativeLatest | undefined): Platform[] {
  return latest
    ? allPlatforms.filter((platform) => latest.packages.some((item) => platformOf(item.target) === platform))
    : component.platforms;
}

// Immutable archives published before Content-Disposition was added to R2.
// Keep newer releases on the browser's native, streaming download path.
const lastUnnamedVersion = new Map([
  ['android', '1.0.2'],
  ['browser', '1.2.1'],
  ['mtp', '1.0.1'],
  ['rdp', '1.2.7'],
  ['spice', '1.0.3'],
  ['vnc', '1.0.3'],
  ['x11', '1.0.1'],
]);

function PackageLink({id, version, item}: {id: string; version: string; item: NativePackage}) {
  const [busy, setBusy] = useState(false);
  const legacy = lastUnnamedVersion.get(id);

  async function download(event: React.MouseEvent<HTMLAnchorElement>) {
    if (!legacy || compareVersions(version, legacy) > 0 || event.button !== 0 ||
        event.metaKey || event.ctrlKey || event.altKey || event.shiftKey || event.defaultPrevented) {
      return;
    }
    event.preventDefault();
    if (busy) {
      return;
    }

    setBusy(true);
    try {
      const response = await fetch(item.url, {redirect: 'error'});
      if (!response.ok) {
        throw new Error('Package download failed');
      }
      const archive = await response.blob();
      if (archive.size !== item.size) {
        throw new Error('Unexpected package size');
      }
      const link = document.createElement('a');
      link.download = packageFilename(id, version, item);
      link.href = URL.createObjectURL(archive);
      // Give the browser time to start saving before releasing the blob.
      window.setTimeout(() => URL.revokeObjectURL(link.href), 60000);
      link.click();
    } catch {
      window.location.assign(item.url);
    } finally {
      setBusy(false);
    }
  }

  return (
    <a href={item.url} onClick={download} aria-busy={busy}>
      {busy ? <Translate>下载中…</Translate> : describeVariant(item)}
    </a>
  );
}

function packageFilename(id: string, version: string, {target, runtime}: NativePackage): string {
  const arch = target.startsWith('aarch64') ? 'arm64' : 'x64';
  const platform = platformOf(target)?.toLowerCase();
  const suffix = platform === 'linux' ? `-${runtime.replace(/[^a-z0-9.-]/gi, '_')}` : '';
  return `nyaterm-${id}-${version}-${platform}-${arch}${suffix}.zip`;
}

function describeVariant({target, runtime}: NativePackage): string {
  const arch = target.startsWith('aarch64') ? 'ARM64' : 'x64';
  const platform = platformOf(target);

  if (platform === 'macOS') {
    return arch === 'ARM64' ? 'Apple Silicon' : 'Intel';
  }
  if (platform === 'Linux') {
    return `${arch} · ${runtime.replace(/^glibc-/, 'glibc ') || 'gnu'}`;
  }
  return platform ? arch : target;
}

// Indexes publish the host requirement as a semver range such as ">=2.0.8, <3".
// A range of any other shape is shown unchanged.
function describeHostVersion(range: string): string {
  const match = /^>=\s*(\d+)\.(\d+)\.(\d+)(?:\s*,\s*<\s*(\d+)(?:\.0){0,2})?$/.exec(range.trim());
  if (!match) {
    return range;
  }

  const [, major, minor, patch, upper] = match;
  const minimum = `${major}.${minor}.${patch}`;
  if (upper === undefined) {
    return translate({message: '{minimum} 及以上'}, {minimum});
  }
  if (Number(upper) !== Number(major) + 1) {
    return range;
  }
  return minor === '0' && patch === '0'
    ? `${major}.x`
    : translate({message: '{major}.x（{minimum} 及以上）'}, {major, minimum});
}

function getNativeComponents(): NativeComponent[] {
  const remoteDesktop = translate({message: '远程桌面'});
  const device = translate({message: '设备'});
  const display = translate({message: '图形应用'});

  return [
    {
      id: 'rdp',
      name: translate({message: '内置 RDP'}),
      category: remoteDesktop,
      description: translate({message: '跨平台独立远程桌面引擎（IronRDP）。'}),
      note: translate({message: 'Windows 上也可以改用系统自带的 Windows Native RDP，无需安装此组件。'}),
      platforms: ['Windows', 'macOS', 'Linux'],
      doc: {to: '/docs/guide/rdp', label: translate({message: 'RDP 使用说明'})},
    },
    {
      id: 'vnc',
      name: 'VNC',
      category: remoteDesktop,
      description: translate({message: 'RFB 图形远程桌面连接与剪贴板同步。'}),
      platforms: ['Windows', 'macOS', 'Linux'],
      doc: {to: '/docs/guide/vnc', label: translate({message: 'VNC 使用说明'})},
    },
    {
      id: 'spice',
      name: 'SPICE',
      category: remoteDesktop,
      description: translate({message: 'QEMU / Proxmox 虚拟机图形桌面协议。'}),
      platforms: ['Windows', 'macOS', 'Linux'],
    },
    {
      id: 'android',
      name: 'Android',
      category: device,
      description: translate({message: 'ADB 设备投屏与交互控制（scrcpy）。'}),
      note: translate({message: '组件内含 ADB、投屏 helper 和 FFmpeg。'}),
      platforms: ['Windows', 'macOS', 'Linux'],
    },
    {
      id: 'mtp',
      name: 'Android MTP',
      category: device,
      description: translate({message: '无需 USB 调试的 USB 文件浏览与传输。'}),
      platforms: ['Windows', 'macOS', 'Linux'],
    },
    {
      id: 'x11',
      name: 'X11 Server',
      category: display,
      description: translate({message: 'SSH 远程图形应用显示支持。'}),
      note: translate({
        message: '仅用于 Windows x64（VcXsrv）；macOS 使用自行安装的 XQuartz，Linux 复用当前桌面的 X 服务。',
      }),
      platforms: ['Windows'],
      doc: {to: '/docs/guide/ssh-connection', label: translate({message: 'SSH 连接说明'})},
    },
    {
      id: 'browser',
      name: translate({message: '浏览器'}),
      category: display,
      description: translate({message: '隔离运行的内嵌浏览器组件。'}),
      platforms: ['Windows', 'Linux'],
    },
  ];
}

function getCapabilityLabels(): Record<string, string> {
  return {
    network: translate({message: '访问指定网站'}),
    local_files_read: translate({message: '读取本地目录'}),
    local_files_write: translate({message: '写入本地目录'}),
    remote_files_read: translate({message: '读取远程文件'}),
    remote_files_write: translate({message: '写入远程文件'}),
    sessions_read: translate({message: '查看连接列表'}),
    terminal_read: translate({message: '读取终端内容'}),
    terminal_write: translate({message: '向终端输入'}),
    remote_execute: translate({message: '执行远程命令'}),
    process_execute: translate({message: '启动本地程序'}),
    storage: translate({message: '保存插件设置'}),
    ui: translate({message: '显示工具面板'}),
  };
}

// The same glyphs the application shows for each component.
const strokeIcons: Record<string, ReactNode> = {
  rdp: (
    <>
      <rect x="2" y="3" width="15" height="12" rx="2" />
      <path d="M6 19h7m-3-4v4" />
      <rect x="17" y="10" width="5" height="11" rx="1.5" />
    </>
  ),
  vnc: (
    <>
      <rect x="3" y="4" width="18" height="16" rx="3" />
      <path d="m8 11 4-4 4 4m-4-4v10" />
    </>
  ),
  spice: (
    <>
      <rect x="3" y="4" width="18" height="13" rx="2" />
      <path d="M8 21h8m-4-4v4m-2-14 5 4-5 3z" />
    </>
  ),
  x11: (
    <>
      <rect x="3" y="4" width="18" height="16" rx="2" />
      <path d="M3 9h18M6 6.5h.1m3 0h.1" />
    </>
  ),
  browser: (
    <>
      <circle cx="12" cy="12" r="9" />
      <path d="M3 12h18" />
      <path d="M12 3c2.2 2.4 3.6 5.5 3.6 9s-1.4 6.6-3.6 9c-2.2-2.4-3.6-5.5-3.6-9s1.4-6.6 3.6-9z" />
    </>
  ),
  extension: <path d="M3 3h6v6H3z M17 2l5 5-5 5-5-5z M3 15h6v6H3z M15 15h6v6h-6z" />,
};

function PluginIcon({name}: {name: string}) {
  const android = useBaseUrl('/img/os/android.svg');

  return (
    <span className={styles.icon} aria-hidden="true">
      {name === 'android' || name === 'mtp' ? (
        <img src={android} alt="" />
      ) : (
        <svg
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          strokeWidth="1.7"
          strokeLinecap="round"
          strokeLinejoin="round">
          {strokeIcons[name] ?? strokeIcons.extension}
        </svg>
      )}
    </span>
  );
}

function Tile({
  id,
  icon,
  name,
  description,
  meta,
  version,
  footnote,
  onOpen,
}: {
  id?: string;
  icon: string;
  name: string;
  description: string;
  meta: string;
  version: ReactNode;
  footnote?: string;
  onOpen: () => void;
}) {
  return (
    <article id={id} className={styles.tile}>
      <PluginIcon name={icon} />
      <Heading as="h3" className={styles.tileTitle}>
        <button type="button" className={styles.tileButton} aria-haspopup="dialog" onClick={onOpen}>
          {name}
        </button>
      </Heading>
      <p className={styles.tileBody}>{description}</p>
      <div className={styles.tileMeta}>
        <span>{meta}</span>
        {version}
      </div>
      {footnote ? <div className={styles.tileFoot}>{footnote}</div> : null}
    </article>
  );
}

function ComponentDetail({component, remote}: {component: NativeComponent; remote: Remote<Record<string, NativeLatest>>}) {
  const latest = remote.status === 'ready' ? remote.data[component.id] : undefined;
  const platforms = supportedPlatforms(component, latest);

  return (
    <>
      <p className={styles.detailBody}>{component.description}</p>
      {component.note ? <p className={styles.detailNote}>{component.note}</p> : null}

      <dl className={styles.facts}>
        <div>
          <dt>
            <Translate>平台</Translate>
          </dt>
          <dd>
            <ul className={styles.platforms}>
              {allPlatforms.map((platform) => {
                const unsupported = platforms.includes(platform)
                  ? undefined
                  : translate({message: '{platform}：不支持'}, {platform});
                return (
                  <li
                    key={platform}
                    className={clsx(unsupported && styles.platformOff)}
                    title={unsupported}
                    aria-label={unsupported}>
                    {platform}
                  </li>
                );
              })}
            </ul>
          </dd>
        </div>
        <div>
          <dt>
            <Translate>适用的 NyaTerm 版本</Translate>
          </dt>
          <dd>
            {remote.status === 'loading' ? <span className={styles.skeleton} aria-hidden="true" /> : null}
            {remote.status === 'loading' ? null : latest?.hostVersion ? describeHostVersion(latest.hostVersion) : '—'}
          </dd>
        </div>
      </dl>

      {component.doc ? (
        <Link className={styles.detailLink} to={component.doc.to}>
          {component.doc.label}
        </Link>
      ) : null}

      <Heading as="h3" className={styles.subTitle}>
        <Translate>离线安装包</Translate>
      </Heading>
      {latest ? (
        <>
          <p className={styles.detailNote}>
            <Translate>下载与目标设备的系统和架构一致的 ZIP，再在应用的“插件”中导入。应用会校验官方签名。</Translate>
          </p>
          <div className={styles.packages}>
            {allPlatforms.map((platform) => {
              const packages = latest.packages.filter((item) => platformOf(item.target) === platform);
              if (packages.length === 0) {
                return null;
              }

              return (
                <section key={platform}>
                  <Heading as="h4" className={styles.packageHead}>
                    {platform}
                  </Heading>
                  <ul className={styles.packageList}>
                    {packages.map((item) => (
                      <li key={item.url}>
                        <PackageLink id={component.id} version={latest.version} item={item} />
                        <span>{formatSize(item.size)}</span>
                      </li>
                    ))}
                  </ul>
                </section>
              );
            })}
          </div>
        </>
      ) : (
        <p className={styles.catalogState}>
          {remote.status === 'loading' ? (
            <Translate>读取中…</Translate>
          ) : (
            <Translate>暂时无法读取组件版本信息，实际可用版本以应用内的“插件”为准。</Translate>
          )}
        </p>
      )}
    </>
  );
}

function ExtensionDetail({extension}: {extension: ExtensionListing}) {
  const labels = getCapabilityLabels();

  return (
    <>
      <p className={styles.detailBody}>{extension.description}</p>
      {extension.capabilities.length > 0 ? (
        <>
          <Heading as="h3" className={styles.subTitle}>
            <Translate>申请的能力</Translate>
          </Heading>
          <ul className={styles.chips}>
            {extension.capabilities.map((capability) => (
              <li key={capability}>{labels[capability] ?? capability}</li>
            ))}
          </ul>
        </>
      ) : null}
    </>
  );
}

function DetailDialog({
  selection,
  native,
  onClose,
}: {
  selection: Selection | null;
  native: Remote<Record<string, NativeLatest>>;
  onClose: () => void;
}) {
  const ref = useRef<HTMLDialogElement>(null);

  useEffect(() => {
    const dialog = ref.current;
    if (selection && dialog && !dialog.open) {
      dialog.showModal();
    }
  }, [selection]);

  let content: ReactNode = null;
  if (selection) {
    const latest =
      selection.kind === 'component' && native.status === 'ready' ? native.data[selection.component.id] : undefined;
    const meta =
      selection.kind === 'component'
        ? [selection.component.category, latest ? `v${latest.version}` : '']
        : [selection.extension.publisher, `v${selection.extension.version}`];

    content = (
      <div className={styles.dialogInner}>
        <header className={styles.dialogHead}>
          <PluginIcon name={selection.kind === 'component' ? selection.component.id : 'extension'} />
          <div className={styles.dialogHeading}>
            <h2 id="plugin-detail-title" className={styles.dialogTitle}>
              {selection.kind === 'component' ? selection.component.name : selection.extension.name}
            </h2>
            <p className={styles.dialogMeta}>{meta.filter(Boolean).join(' · ')}</p>
          </div>
          <button
            type="button"
            className={styles.dialogClose}
            aria-label={translate({message: '关闭'})}
            onClick={() => ref.current?.close()}>
            <svg viewBox="0 0 24 24" aria-hidden="true">
              <path d="M19 6.41 17.59 5 12 10.59 6.41 5 5 6.41 10.59 12 5 17.59 6.41 19 12 13.41 17.59 19 19 17.59 13.41 12z" />
            </svg>
          </button>
        </header>
        {selection.kind === 'component' ? (
          <ComponentDetail component={selection.component} remote={native} />
        ) : (
          <ExtensionDetail extension={selection.extension} />
        )}
      </div>
    );
  }

  // The panel fills the dialog box, so a click that lands on the dialog element
  // itself is a click on the backdrop.
  return (
    <dialog
      ref={ref}
      className={styles.dialog}
      aria-labelledby="plugin-detail-title"
      onClose={onClose}
      onClick={(event) => {
        if (event.target === ref.current) {
          ref.current.close();
        }
      }}>
      {content}
    </dialog>
  );
}

export default function PluginsPage(): React.ReactElement {
  const native = useRemote(nativeIndexUrls, collectLatest);
  const extensions = useRemote([extensionCatalogUrl], ([document]) => collectExtensions(document));
  const [query, setQuery] = useState('');
  const [selection, setSelection] = useState<Selection | null>(null);

  const needle = query.trim().toLowerCase();
  const searching = needle !== '';
  const matches = (...fields: string[]) => !searching || fields.some((field) => field.toLowerCase().includes(needle));

  const components = getNativeComponents().filter((component) =>
    matches(component.id, component.name, component.category, component.description, component.note ?? ''),
  );
  const listings = (extensions.status === 'ready' ? extensions.data : []).filter((extension) =>
    matches(extension.id, extension.name, extension.publisher, extension.description),
  );
  const capabilities = Object.entries(getCapabilityLabels());
  const searchLabel = translate({message: '搜索组件和扩展'});

  return (
    <Layout
      title={translate({message: '插件'})}
      description={translate({message: 'NyaTerm 的官方原生组件与 WASM 扩展：按需安装、签名校验、按范围授权'})}>
      <PageHero
        eyebrow={<Translate>插件</Translate>}
        title={<Translate>需要时再安装的组件与扩展</Translate>}
        actions={
          <label className={styles.search}>
            <svg
              viewBox="0 0 24 24"
              fill="none"
              stroke="currentColor"
              strokeWidth="2"
              strokeLinecap="round"
              aria-hidden="true">
              <circle cx="11" cy="11" r="7" />
              <path d="m20 20-3.5-3.5" />
            </svg>
            <input
              type="search"
              className={styles.searchInput}
              value={query}
              placeholder={searchLabel}
              aria-label={searchLabel}
              onChange={(event) => setQuery(event.target.value)}
            />
          </label>
        }>
        <Translate>主安装包只含应用本身，远程桌面、Android、X11 等能力按需安装。</Translate>
      </PageHero>

      <main className={styles.page}>
        {searching && components.length === 0 && listings.length === 0 ? (
          <section className="container">
            <p className={styles.catalogState} aria-live="polite">
              {translate({message: '没有与“{query}”匹配的组件或扩展。'}, {query: query.trim()})}
            </p>
          </section>
        ) : null}

        {!searching || components.length > 0 ? (
          <section className="container">
            <div className={styles.sectionHead}>
              <Heading as="h2" id="native" className={styles.sectionTitle}>
                <Translate>官方原生组件</Translate>
              </Heading>
              <Link className={styles.sectionLink} to="/docs/getting-started/installation">
                <Translate>安装说明</Translate>
              </Link>
            </div>
            <p className={styles.sectionLead}>
              <Translate>独立于应用版本发布，带官方签名。在应用的“插件”中安装，或在第一次用到时按提示下载。</Translate>
            </p>
            <div className={styles.tiles}>
              {components.map((component) => {
                const latest = native.status === 'ready' ? native.data[component.id] : undefined;
                return (
                  <Tile
                    key={component.id}
                    id={component.id}
                    icon={component.id}
                    name={component.name}
                    description={component.description}
                    meta={component.category}
                    version={
                      latest ? (
                        <span className={styles.badge}>v{latest.version}</span>
                      ) : native.status === 'loading' ? (
                        <span className={clsx(styles.skeleton, styles.badgeSkeleton)} aria-hidden="true" />
                      ) : null
                    }
                    footnote={supportedPlatforms(component, latest).join(' · ')}
                    onOpen={() => setSelection({kind: 'component', component})}
                  />
                );
              })}
            </div>
          </section>
        ) : null}

        {!searching || listings.length > 0 ? (
          <section className="container">
            <div className={styles.sectionHead}>
              <Heading as="h2" id="extensions" className={styles.sectionTitle}>
                <Translate>WASM 扩展</Translate>
              </Heading>
              <Link className={styles.sectionLink} href={`${pluginRepositoryUrl}/blob/main/CONTRIBUTING.md`}>
                <Translate>提交指南</Translate>
              </Link>
            </div>
            <p className={styles.sectionLead}>
              <Translate>
                扩展声明自己需要的能力，每项能力由你按具体范围授权，可以随时撤销；官方目录中的发布包在安装前校验签名。
              </Translate>
            </p>
            {listings.length > 0 ? (
              <div className={styles.tiles}>
                {listings.map((extension) => (
                  <Tile
                    key={extension.id}
                    icon="extension"
                    name={extension.name}
                    description={extension.description}
                    meta={extension.publisher}
                    version={<span className={styles.badge}>v{extension.version}</span>}
                    onOpen={() => setSelection({kind: 'extension', extension})}
                  />
                ))}
              </div>
            ) : (
              <p className={styles.catalogState}>
                {extensions.status === 'loading' ? (
                  <Translate>正在读取官方扩展目录…</Translate>
                ) : extensions.status === 'failed' ? (
                  <Translate>暂时无法读取官方扩展目录，请在应用的“发现”中查看。</Translate>
                ) : (
                  <Translate>官方扩展目录目前还没有上架扩展。目录更新后，这里和应用内的“发现”会同步显示。</Translate>
                )}
              </p>
            )}
          </section>
        ) : null}

        {searching ? null : (
          <section className={clsx('container', styles.split)}>
            <div>
              <Heading as="h3" className={styles.subTitle}>
                <Translate>扩展可以申请的能力</Translate>
              </Heading>
              <ul className={styles.capabilities}>
                {capabilities.map(([id, label]) => (
                  <li key={id}>
                    <span>{label}</span>
                    <code>{id}</code>
                  </li>
                ))}
              </ul>
            </div>
            <div>
              <Heading as="h3" className={styles.subTitle}>
                <Translate>开发与提交扩展</Translate>
              </Heading>
              <p className={styles.detailBody}>
                <Translate>
                  扩展目录、提交记录和签名工具都在独立的 nyaterm-plugins 仓库中维护。应用内的“插件”也支持从文件安装和注册开发目录，便于本地调试。
                </Translate>
              </p>
              <ul className={styles.links}>
                <li>
                  <Link href={pluginRepositoryUrl}>nyakang/nyaterm-plugins</Link>
                </li>
                <li>
                  <Link href={`${pluginRepositoryUrl}/blob/main/SECURITY.md`}>
                    <Translate>信任与吊销说明</Translate>
                  </Link>
                </li>
              </ul>
            </div>
          </section>
        )}

        <DetailDialog selection={selection} native={native} onClose={() => setSelection(null)} />
      </main>
    </Layout>
  );
}
