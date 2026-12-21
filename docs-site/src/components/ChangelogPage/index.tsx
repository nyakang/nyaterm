import React, {memo, useEffect, useMemo, useRef, useState, type ReactNode} from 'react';
import Layout from '@theme/Layout';
import Heading from '@theme/Heading';
import Link from '@docusaurus/Link';
import Translate, {translate} from '@docusaurus/Translate';

import PageHero from '@site/src/components/PageHero';
import type {ChangelogRelease} from '@site/src/plugins/changelog';

import styles from './styles.module.css';

const repositoryUrl = 'https://github.com/nyakang/nyaterm';

type ReleaseView = ChangelogRelease & {
  id: string;
  label: string;
  /** `2.x` for numbered releases, empty for entries such as Unreleased. */
  line: string;
  prerelease: boolean;
};

type ReleaseGroup = {
  line: string;
  releases: ReleaseView[];
};

function toReleaseView(release: ChangelogRelease): ReleaseView {
  const numbered = /^(\d+)\.\d+\.\d+/.exec(release.version);
  const slug = release.version.toLowerCase().replace(/[^a-z0-9]+/g, '-');

  return {
    ...release,
    id: numbered ? `v${slug}` : slug,
    label: numbered
      ? `v${release.version}`
      : release.version === 'Unreleased'
        ? translate({message: '未发布'})
        : release.version,
    line: numbered ? `${numbered[1]}.x` : '',
    prerelease: numbered !== null && release.version.includes('-'),
  };
}

function groupByLine(releases: ReleaseView[]): ReleaseGroup[] {
  const groups: ReleaseGroup[] = [];
  for (const release of releases) {
    const group = groups.find((candidate) => candidate.line === release.line);
    if (group) {
      group.releases.push(release);
    } else {
      groups.push({line: release.line, releases: [release]});
    }
  }
  return groups;
}

// Changelog items use a small inline subset: `code`, **bold**, issue or pull
// request numbers and GitHub handles. The leading character is captured rather
// than matched with a lookbehind, which older Safari cannot parse.
const INLINE =
  /`([^`]+)`|\*\*([^*]+)\*\*|(^|[\s(,，（、])#(\d+)\b|(^|[\s(,，（、])@([A-Za-z\d][A-Za-z\d-]*)(?![\w/-])/g;

function renderInline(text: string): ReactNode[] {
  const nodes: ReactNode[] = [];
  let cursor = 0;

  for (const match of text.matchAll(INLINE)) {
    const [whole, code, bold, issueLead, issue, userLead, user] = match;
    const start = (match.index ?? 0) + (issueLead ?? userLead ?? '').length;
    if (start > cursor) {
      nodes.push(text.slice(cursor, start));
    }

    if (code !== undefined) {
      nodes.push(<code key={start}>{code}</code>);
    } else if (bold !== undefined) {
      nodes.push(<strong key={start}>{bold}</strong>);
    } else if (issue !== undefined) {
      nodes.push(
        <a key={start} href={`${repositoryUrl}/issues/${issue}`} target="_blank" rel="noreferrer">
          #{issue}
        </a>,
      );
    } else {
      nodes.push(
        <a key={start} href={`https://github.com/${user}`} target="_blank" rel="noreferrer">
          @{user}
        </a>,
      );
    }

    cursor = (match.index ?? 0) + whole.length;
  }

  if (cursor < text.length) {
    nodes.push(text.slice(cursor));
  }

  return nodes;
}

function useActiveRelease(ids: string[]): string {
  const [activeId, setActiveId] = useState(ids[0] ?? '');

  useEffect(() => {
    const headings = ids
      .map((id) => document.getElementById(id))
      .filter((node): node is HTMLElement => node !== null);
    if (headings.length === 0) {
      return;
    }

    let frame = 0;

    const update = () => {
      frame = 0;
      // A release becomes current once its heading passes the line an anchor
      // jump lands on, so following a link always marks its own target.
      const line = parseFloat(getComputedStyle(headings[0]).scrollMarginTop) + 24;
      let current = headings[0];
      for (const heading of headings) {
        if (heading.getBoundingClientRect().top > line) {
          break;
        }
        current = heading;
      }

      // The last short releases can never reach that line; at the end of the
      // page prefer the linked release, then the final one.
      const root = document.documentElement;
      if (window.innerHeight + window.scrollY >= root.scrollHeight - 2) {
        const linked = headings.find((heading) => heading.id === window.location.hash.slice(1));
        current =
          linked && linked.getBoundingClientRect().top > line ? linked : headings[headings.length - 1];
      }

      setActiveId(current.id);
    };

    const schedule = () => {
      if (!frame) {
        frame = requestAnimationFrame(update);
      }
    };

    update();
    window.addEventListener('scroll', schedule, {passive: true});
    window.addEventListener('resize', schedule);
    window.addEventListener('hashchange', schedule);

    return () => {
      window.removeEventListener('scroll', schedule);
      window.removeEventListener('resize', schedule);
      window.removeEventListener('hashchange', schedule);
      if (frame) {
        cancelAnimationFrame(frame);
      }
    };
  }, [ids]);

  return activeId;
}

function VersionNav({groups, activeId}: {groups: ReleaseGroup[]; activeId: string}) {
  const navRef = useRef<HTMLElement>(null);
  const activeLine = groups.find((group) => group.releases.some((release) => release.id === activeId))?.line;
  const [openLines, setOpenLines] = useState<string[]>(() => groups.slice(0, 1).map((group) => group.line));

  useEffect(() => {
    if (activeLine !== undefined) {
      setOpenLines((lines) => (lines.includes(activeLine) ? lines : [...lines, activeLine]));
    }
  }, [activeLine]);

  // Keep the current version in view inside the list without scrolling the page.
  useEffect(() => {
    const nav = navRef.current;
    const link = nav?.querySelector<HTMLElement>('[aria-current="true"]');
    if (!nav || !link) {
      return;
    }

    const top = link.offsetTop;
    const bottom = top + link.offsetHeight;
    if (top < nav.scrollTop + 40) {
      nav.scrollTop = top - 40;
    } else if (bottom > nav.scrollTop + nav.clientHeight - 16) {
      nav.scrollTop = bottom - nav.clientHeight + 16;
    }
  }, [activeId, openLines]);

  const renderLinks = (releases: ReleaseView[]) => (
    <ul className={styles.versionList}>
      {releases.map((release) => (
        <li key={release.id}>
          <a
            className={styles.versionLink}
            href={`#${release.id}`}
            title={release.date || undefined}
            aria-current={release.id === activeId ? 'true' : undefined}>
            {release.label}
          </a>
        </li>
      ))}
    </ul>
  );

  return (
    <nav ref={navRef} className={styles.versions} aria-label={translate({message: '版本列表'})}>
      {groups.map((group) => {
        if (!group.line) {
          return <div key="unnumbered">{renderLinks(group.releases)}</div>;
        }

        const open = openLines.includes(group.line);
        return (
          <div key={group.line} className={styles.versionGroup}>
            <button
              type="button"
              className={styles.groupToggle}
              aria-expanded={open}
              onClick={() =>
                setOpenLines((lines) =>
                  open ? lines.filter((line) => line !== group.line) : [...lines, group.line],
                )
              }>
              <span>{group.line}</span>
              <span className={styles.groupCount}>{group.releases.length}</span>
            </button>
            {open ? renderLinks(group.releases) : null}
          </div>
        );
      })}
    </nav>
  );
}

function VersionSelect({groups, activeId}: {groups: ReleaseGroup[]; activeId: string}) {
  const options = (releases: ReleaseView[]) =>
    releases.map((release) => (
      <option key={release.id} value={release.id}>
        {release.date ? `${release.label} · ${release.date}` : release.label}
      </option>
    ));

  return (
    <div className={styles.jump}>
      <label className={styles.jumpLabel} htmlFor="changelog-jump">
        <Translate>跳转到版本</Translate>
      </label>
      <select
        id="changelog-jump"
        className={styles.jumpSelect}
        value={activeId}
        onChange={(event) => {
          window.location.hash = event.target.value;
        }}>
        {groups.map((group) =>
          group.line ? (
            <optgroup key={group.line} label={group.line}>
              {options(group.releases)}
            </optgroup>
          ) : (
            options(group.releases)
          ),
        )}
      </select>
    </div>
  );
}

const ReleaseList = memo(function ReleaseList({
  releases,
  latestId,
}: {
  releases: ReleaseView[];
  latestId: string | undefined;
}) {
  return (
    <div className={styles.releases}>
      {releases.map((release) => (
        <article key={release.id} className={styles.release}>
          <header className={styles.releaseHeader}>
            <Heading as="h2" id={release.id} className={styles.releaseTitle}>
              {release.label}
            </Heading>
            {release.id === latestId ? (
              <span className={styles.badge}>
                <Translate>最新</Translate>
              </span>
            ) : null}
            {release.prerelease ? (
              <span className={styles.badgeMuted}>
                <Translate>预发布</Translate>
              </span>
            ) : null}
            {release.date ? (
              <time className={styles.releaseDate} dateTime={release.date}>
                {release.date}
              </time>
            ) : null}
          </header>

          {release.sections.map((section, index) => (
            <section key={`${release.id}-${index}`} className={styles.section}>
              <Heading as="h3" id={`${release.id}-${index + 1}`} className={styles.sectionTitle}>
                {section.title}
              </Heading>
              <ul className={styles.items}>
                {section.items.map((item, itemIndex) => (
                  <li key={itemIndex}>{renderInline(item)}</li>
                ))}
              </ul>
            </section>
          ))}
        </article>
      ))}
    </div>
  );
});

function ReleaseOutline({release}: {release: ReleaseView | undefined}) {
  return (
    <aside className={styles.outline}>
      {release && release.sections.length > 0 ? (
        <>
          <p className={styles.outlineTitle}>
            <Translate>本版内容</Translate>
          </p>
          <p className={styles.outlineRelease}>
            {release.label}
            {release.date ? <span>{release.date}</span> : null}
          </p>
          <ul className={styles.outlineList}>
            {release.sections.map((section, index) => (
              <li key={`${release.id}-${index}`}>
                <a href={`#${release.id}-${index + 1}`}>
                  <span>{section.title}</span>
                  <span className={styles.outlineCount}>{section.items.length}</span>
                </a>
              </li>
            ))}
          </ul>
        </>
      ) : null}
      <div className={styles.outlineLinks}>
        <Link href={`${repositoryUrl}/releases`}>
          <Translate>GitHub 发布页</Translate>
        </Link>
        <Link to="/docs/getting-started/migration-v2">
          <Translate>1.x 升级到 2.x 指南</Translate>
        </Link>
      </div>
    </aside>
  );
}

export default function ChangelogPage({releases}: {releases: ChangelogRelease[]}): React.ReactElement {
  const views = useMemo(() => releases.map(toReleaseView), [releases]);
  const groups = useMemo(() => groupByLine(views), [views]);
  const ids = useMemo(() => views.map((release) => release.id), [views]);
  const latestId = useMemo(() => views.find((release) => release.line && !release.prerelease)?.id, [views]);
  const activeId = useActiveRelease(ids);

  return (
    <Layout
      title={translate({message: '更新日志'})}
      description={translate({message: '查看 NyaTerm 的版本演进与功能更新记录'})}>
      <PageHero eyebrow={<Translate>更新日志</Translate>} title={<Translate>项目日志与版本演进</Translate>}>
        <Translate>
          2.x 为原生 GPUI 桌面应用；1.x 记录对应早期 Tauri/WebView 实现（含历史 Web 测试版）。1.x 稳定版与 2.0.0 预览版曾并行开发；未发布部分记录最新版本标签之后的改动。
        </Translate>
      </PageHero>

      <main className={styles.page}>
        <div className="container">
          <VersionSelect groups={groups} activeId={activeId} />
          <div className={styles.layout}>
            <VersionNav groups={groups} activeId={activeId} />
            <ReleaseList releases={views} latestId={latestId} />
            <ReleaseOutline release={views.find((release) => release.id === activeId)} />
          </div>
        </div>
      </main>
    </Layout>
  );
}
