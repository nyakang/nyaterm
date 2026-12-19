import React, {useEffect, useState} from 'react';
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

function describePackage({target, runtime}: NativePackage): string {
  const arch = target.startsWith('aarch64') ? 'ARM64' : 'x64';
  const platform = platformOf(target);

  if (platform === 'macOS') {
    return arch === 'ARM64' ? 'macOS Apple Silicon' : 'macOS Intel';
  }
  if (platform === 'Linux') {
    return `Linux ${arch} · ${runtime.replace(/^glibc-/, 'glibc ') || 'gnu'}`;
  }
  return platform ? `${platform} ${arch}` : target;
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
      note: translate({message: '仅用于 Windows x64（VcXsrv）；macOS 使用自行安装的 XQuartz，Linux 复用当前桌面的 X 服务。'}),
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

function ComponentCard({component, remote}: {component: NativeComponent; remote: Remote<Record<string, NativeLatest>>}) {
  const latest = remote.status === 'ready' ? remote.data[component.id] : undefined;
  const platforms = latest
    ? (['Windows', 'macOS', 'Linux'] as Platform[]).filter((platform) =>
        latest.packages.some((item) => platformOf(item.target) === platform),
      )
    : component.platforms;

  return (
    <article className={styles.card}>
      <div className={styles.cardHead}>
        <Heading as="h3" className={styles.cardTitle}>
          {component.name}
        </Heading>
        <span className={styles.category}>{component.category}</span>
      </div>
      <p className={styles.cardBody}>{component.description}</p>
      {component.note ? <p className={styles.cardNote}>{component.note}</p> : null}

      <dl className={styles.facts}>
        <div>
          <dt>
            <Translate>最新版本</Translate>
          </dt>
          <dd>
            {latest ? (
              `v${latest.version}`
            ) : remote.status === 'loading' ? (
              <Translate>读取中…</Translate>
            ) : (
              <Translate>请在应用内查看</Translate>
            )}
          </dd>
        </div>
        <div>
          <dt>
            <Translate>平台</Translate>
          </dt>
          <dd>{platforms.join(' · ')}</dd>
        </div>
        {latest?.hostVersion ? (
          <div>
            <dt>
              <Translate>适用的 NyaTerm 版本</Translate>
            </dt>
            <dd>{latest.hostVersion}</dd>
          </div>
        ) : null}
      </dl>

      {latest ? (
        <details className={styles.packages}>
          <summary>
            <Translate>离线安装包</Translate>
          </summary>
          <ul>
            {latest.packages.map((item) => (
              <li key={item.url}>
                <a href={item.url}>{describePackage(item)}</a>
                <span>{formatSize(item.size)}</span>
              </li>
            ))}
          </ul>
        </details>
      ) : null}

      {component.doc ? (
        <Link className={styles.cardLink} to={component.doc.to}>
          {component.doc.label}
        </Link>
      ) : null}
    </article>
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
            <span className={styles.category}>v{extension.version}</span>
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
  const components = getNativeComponents();
  const capabilities = Object.entries(getCapabilityLabels());

  const steps = [
    {
      title: translate({message: '在应用内安装'}),
      body: translate({
        message: '打开应用中的“插件”，在“官方组件”里选择需要的组件并安装，可以查看下载进度或随时取消。',
      }),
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
    },
  ];

  return (
    <Layout
      title={translate({message: '插件'})}
      description={translate({message: 'NyaTerm 的官方原生组件与 WASM 扩展：按需安装、签名校验、按范围授权'})}>
      <PageHero eyebrow="Plugins" title={<Translate>需要时再安装的组件与扩展</Translate>}>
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

          <div className={styles.grid}>
            {components.map((component) => (
              <ComponentCard key={component.id} component={component} remote={native} />
            ))}
          </div>

          {native.status === 'failed' ? (
            <p className={styles.catalogState}>
              <Translate>暂时无法读取组件版本信息，上面显示的是固定说明；实际可用版本以应用内的“插件”为准。</Translate>
            </p>
          ) : null}

          <ol className={styles.steps}>
            {steps.map((step) => (
              <li key={step.title}>
                <strong>{step.title}</strong>
                <span>{step.body}</span>
              </li>
            ))}
          </ol>
          <p className={styles.footnote}>
            <Link to="/docs/getting-started/installation">
              <Translate>安装文档中的“按需安装原生组件”</Translate>
            </Link>
          </p>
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
              <ul className={styles.chips}>
                {capabilities.map(([id, label]) => (
                  <li key={id}>{label}</li>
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
