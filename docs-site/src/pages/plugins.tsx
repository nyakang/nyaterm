import React, {useEffect, useState} from 'react';
import clsx from 'clsx';
import Layout from '@theme/Layout';
import Heading from '@theme/Heading';
import Link from '@docusaurus/Link';
import Translate, {translate} from '@docusaurus/Translate';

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
  description: string;
  note?: string;
  platforms: Platform[];
  doc?: {to: string; label: string};
};

type ComponentGroup = {
  id: string;
  title: string;
  components: NativeComponent[];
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

function getComponentGroups(): ComponentGroup[] {
  return [
    {
      id: 'remote-desktop',
      title: translate({message: '远程桌面'}),
      components: [
        {
          id: 'rdp',
          name: translate({message: '内置 RDP'}),
          description: translate({message: '跨平台独立远程桌面引擎（IronRDP）。'}),
          note: translate({message: 'Windows 上也可以改用系统自带的 Windows Native RDP，无需安装此组件。'}),
          platforms: ['Windows', 'macOS', 'Linux'],
          doc: {to: '/docs/guide/rdp', label: translate({message: 'RDP 使用说明'})},
        },
        {
          id: 'vnc',
          name: 'VNC',
          description: translate({message: 'RFB 图形远程桌面连接与剪贴板同步。'}),
          platforms: ['Windows', 'macOS', 'Linux'],
          doc: {to: '/docs/guide/vnc', label: translate({message: 'VNC 使用说明'})},
        },
        {
          id: 'spice',
          name: 'SPICE',
          description: translate({message: 'QEMU / Proxmox 虚拟机图形桌面协议。'}),
          platforms: ['Windows', 'macOS', 'Linux'],
        },
      ],
    },
    {
      id: 'device',
      title: translate({message: '设备'}),
      components: [
        {
          id: 'android',
          name: 'Android',
          description: translate({message: 'ADB 设备投屏与交互控制（scrcpy）。'}),
          note: translate({message: '组件内含 ADB、投屏 helper 和 FFmpeg。'}),
          platforms: ['Windows', 'macOS', 'Linux'],
        },
        {
          id: 'mtp',
          name: 'Android MTP',
          description: translate({message: '无需 USB 调试的 USB 文件浏览与传输。'}),
          platforms: ['Windows', 'macOS', 'Linux'],
        },
      ],
    },
    {
      id: 'display',
      title: translate({message: '图形应用'}),
      components: [
        {
          id: 'x11',
          name: 'X11 Server',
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
          description: translate({message: '隔离运行的内嵌浏览器组件。'}),
          platforms: ['Windows', 'Linux'],
        },
      ],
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

function ComponentCard({component, remote}: {component: NativeComponent; remote: Remote<Record<string, NativeLatest>>}) {
  const loading = remote.status === 'loading';
  const latest = remote.status === 'ready' ? remote.data[component.id] : undefined;
  const platforms = latest
    ? allPlatforms.filter((platform) => latest.packages.some((item) => platformOf(item.target) === platform))
    : component.platforms;

  return (
    <article id={component.id} className={styles.card}>
      <div className={styles.cardHead}>
        <Heading as="h4" className={styles.cardTitle}>
          {component.name}
        </Heading>
        {latest ? <span className={styles.badge}>v{latest.version}</span> : null}
        {loading ? <span className={clsx(styles.skeleton, styles.badgeSkeleton)} aria-hidden="true" /> : null}
      </div>
      <p className={styles.cardBody}>{component.description}</p>
      {component.note ? <p className={styles.cardNote}>{component.note}</p> : null}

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
            {loading ? <span className={styles.skeleton} aria-hidden="true" /> : null}
            {loading ? null : latest?.hostVersion ? describeHostVersion(latest.hostVersion) : '—'}
          </dd>
        </div>
      </dl>

      <div className={styles.cardLinks}>
        {component.doc ? <Link to={component.doc.to}>{component.doc.label}</Link> : null}
        <a className={styles.offlineLink} href={latest ? `#offline-${component.id}` : '#offline'}>
          <Translate>离线安装包</Translate>
        </a>
      </div>
    </article>
  );
}

function OfflinePackages({
  components,
  remote,
}: {
  components: NativeComponent[];
  remote: Remote<Record<string, NativeLatest>>;
}) {
  if (remote.status === 'loading') {
    return (
      <p className={styles.catalogState}>
        <Translate>读取中…</Translate>
      </p>
    );
  }

  if (remote.status === 'failed') {
    return (
      <p className={styles.catalogState}>
        <Translate>暂时无法读取组件版本信息，上面显示的是固定说明；实际可用版本以应用内的“插件”为准。</Translate>
      </p>
    );
  }

  return (
    <div className={styles.offlineFrame}>
      <table className={styles.offlineTable} aria-labelledby="offline">
        <thead>
          <tr>
            <th scope="col">
              <Translate>组件</Translate>
            </th>
            <th scope="col">
              <Translate>版本</Translate>
            </th>
            {allPlatforms.map((platform) => (
              <th key={platform} scope="col">
                {platform}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {components.map((component) => {
            const latest = remote.data[component.id];
            if (!latest) {
              return null;
            }

            return (
              <tr key={component.id} id={`offline-${component.id}`}>
                <th scope="row">{component.name}</th>
                <td className={styles.offlineVersion}>v{latest.version}</td>
                {allPlatforms.map((platform) => {
                  const packages = latest.packages.filter((item) => platformOf(item.target) === platform);
                  if (packages.length === 0) {
                    return (
                      <td
                        key={platform}
                        className={styles.offlineEmpty}
                        aria-label={translate({message: '{platform}：不支持'}, {platform})}>
                        —
                      </td>
                    );
                  }

                  return (
                    <td key={platform} data-label={platform}>
                      <ul className={styles.packageList}>
                        {packages.map((item) => (
                          <li key={item.url}>
                            <a href={item.url}>{describeVariant(item)}</a>
                            <span>{formatSize(item.size)}</span>
                          </li>
                        ))}
                      </ul>
                    </td>
                  );
                })}
              </tr>
            );
          })}
        </tbody>
      </table>
    </div>
  );
}

function ExtensionCatalog() {
  const remote = useRemote([extensionCatalogUrl], ([document]) => collectExtensions(document));
  const labels = getCapabilityLabels();

  if (remote.status === 'loading') {
    return (
      <p className={styles.catalogState}>
        <Translate>正在读取官方扩展目录…</Translate>
      </p>
    );
  }

  if (remote.status === 'failed') {
    return (
      <p className={styles.catalogState}>
        <Translate>暂时无法读取官方扩展目录，请在应用的“发现”中查看。</Translate>
      </p>
    );
  }

  if (remote.data.length === 0) {
    return (
      <p className={styles.catalogState}>
        <Translate>官方扩展目录目前还没有上架扩展。目录更新后，这里和应用内的“发现”会同步显示。</Translate>
      </p>
    );
  }

  return (
    <div className={styles.grid}>
      {remote.data.map((extension) => (
        <article key={extension.id} className={styles.card}>
          <div className={styles.cardHead}>
            <Heading as="h3" className={styles.cardTitle}>
              {extension.name}
            </Heading>
            <span className={styles.badge}>v{extension.version}</span>
          </div>
          <p className={styles.cardBody}>{extension.description}</p>
          {extension.publisher ? (
            <p className={styles.cardNote}>
              <Translate>发布者</Translate>: {extension.publisher}
            </p>
          ) : null}
          {extension.capabilities.length > 0 ? (
            <ul className={styles.chips}>
              {extension.capabilities.map((capability) => (
                <li key={capability}>{labels[capability] ?? capability}</li>
              ))}
            </ul>
          ) : null}
        </article>
      ))}
    </div>
  );
}

export default function PluginsPage(): React.ReactElement {
  const native = useRemote(nativeIndexUrls, collectLatest);
  const groups = getComponentGroups();
  const capabilities = Object.entries(getCapabilityLabels());

  const steps = [
    {
      title: translate({message: '在应用内安装'}),
      body: translate({
        message: '打开应用中的“插件”，在“官方组件”里选择需要的组件并安装，可以查看下载进度或随时取消。',
      }),
      link: (
        <Link to="/docs/getting-started/installation">
          <Translate>安装文档中的“按需安装原生组件”</Translate>
        </Link>
      ),
    },
    {
      title: translate({message: '或者等到用时再装'}),
      body: translate({
        message: '第一次使用需要组件的功能时，NyaTerm 会先询问是否下载；安装完成后继续刚才仍然有效的连接。',
      }),
    },
    {
      title: translate({message: '离线环境'}),
      body: translate({
        message: '在能联网的设备上下载与目标平台对应的组件 ZIP，再用“从文件导入组件”安装。应用会校验官方签名，校验失败的包不会被安装。',
      }),
      link: (
        <a href="#offline">
          <Translate>查看离线安装包</Translate>
        </a>
      ),
    },
  ];

  return (
    <Layout
      title={translate({message: '插件'})}
      description={translate({message: 'NyaTerm 的官方原生组件与 WASM 扩展：按需安装、签名校验、按范围授权'})}>
      <PageHero eyebrow={<Translate>插件</Translate>} title={<Translate>需要时再安装的组件与扩展</Translate>}>
        <Translate>
          NyaTerm 的主安装包只包含应用本身和 MCP helper。远程桌面、Android、X11 和浏览器等能力以官方签名的原生组件提供，按需安装；WASM 扩展则在受限的权限范围内为工作区增加新动作。
        </Translate>
      </PageHero>

      <main className={styles.page}>
        <section className="container">
          <div className={styles.sectionHead}>
            <Heading as="h2" id="native" className={styles.sectionTitle}>
              <Translate>官方原生组件</Translate>
            </Heading>
            <p className={styles.sectionLead}>
              <Translate>
                每个组件独立发布和更新，与应用版本解耦。兼容的已安装版本会在应用升级后保留，更新由你手动执行，也可以回退到上一个组件版本。
              </Translate>
            </p>
          </div>

          <ol className={styles.steps}>
            {steps.map((step) => (
              <li key={step.title}>
                <strong>{step.title}</strong>
                <span>{step.body}</span>
                {step.link}
              </li>
            ))}
          </ol>

          <div className={styles.groups}>
            {groups.map((group) => (
              <section key={group.id}>
                <Heading as="h3" className={styles.groupTitle}>
                  {group.title}
                </Heading>
                <div className={styles.componentGrid}>
                  {group.components.map((component) => (
                    <ComponentCard key={component.id} component={component} remote={native} />
                  ))}
                </div>
              </section>
            ))}
          </div>

          <div className={styles.offline}>
            <Heading as="h3" id="offline" className={styles.subTitle}>
              <Translate>离线安装包</Translate>
            </Heading>
            <p className={styles.offlineLead}>
              <Translate>各组件最新版本的 ZIP 包，请选择与目标设备的系统和架构一致的一项。</Translate>
            </p>
            <OfflinePackages components={groups.flatMap((group) => group.components)} remote={native} />
          </div>
        </section>

        <section className="container">
          <div className={styles.sectionHead}>
            <Heading as="h2" id="extensions" className={styles.sectionTitle}>
              <Translate>WASM 扩展</Translate>
            </Heading>
            <p className={styles.sectionLead}>
              <Translate>
                扩展使用 v2 清单声明自己需要的能力。每项能力都要由你针对具体范围授权，例如某个网站、某个目录、某个本地程序或某条连接，并且可以随时撤销。官方目录中的发布包带有独立签名，安装前会校验。
              </Translate>
            </p>
          </div>

          <ExtensionCatalog />

          <div className={styles.split}>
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
              <p className={styles.cardBody}>
                <Translate>
                  扩展目录、提交记录和签名工具都在独立的 nyaterm-plugins 仓库中维护。应用内的“插件”也支持从文件安装和注册开发目录，便于本地调试。
                </Translate>
              </p>
              <ul className={styles.links}>
                <li>
                  <Link href={pluginRepositoryUrl}>nyakang/nyaterm-plugins</Link>
                </li>
                <li>
                  <Link href={`${pluginRepositoryUrl}/blob/main/CONTRIBUTING.md`}>
                    <Translate>提交指南</Translate>
                  </Link>
                </li>
                <li>
                  <Link href={`${pluginRepositoryUrl}/blob/main/SECURITY.md`}>
                    <Translate>信任与吊销说明</Translate>
                  </Link>
                </li>
              </ul>
            </div>
          </div>
        </section>
      </main>
    </Layout>
  );
}
