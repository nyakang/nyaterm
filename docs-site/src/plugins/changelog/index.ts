import fs from 'node:fs/promises';
import path from 'node:path';

import type {LoadContext, Plugin} from '@docusaurus/types';

export type ChangelogSection = {
  title: string;
  items: string[];
};

export type ChangelogRelease = {
  /** `2.1.5`, `2.0.0-preview.9` or `Unreleased`. */
  version: string;
  date: string;
  sections: ChangelogSection[];
};

const RELEASE_HEADING = /^\[([^\]]+)\](?:\s+-\s+(\S.*))?$/;

// Every non-blank line below the first release must be a release heading, a
// section heading, a list item or the indented continuation of one. Anything
// else fails the build instead of silently vanishing from the published page.
export function parseChangelog(markdown: string, source: string): ChangelogRelease[] {
  const releases: ChangelogRelease[] = [];
  const seen = new Set<string>();
  let release: ChangelogRelease | undefined;
  let section: ChangelogSection | undefined;

  markdown.split(/\r?\n/).forEach((raw, index) => {
    const line = raw.trimEnd();
    const fail = (reason: string): never => {
      throw new Error(`${source}:${index + 1}: ${reason}`);
    };

    if (line.startsWith('## ')) {
      const match = RELEASE_HEADING.exec(line.slice(3).trim());
      if (!match) {
        return fail('release headings must look like "## [1.2.3] - 2026-01-31" or "## [Unreleased]"');
      }
      if (seen.has(match[1])) {
        return fail(`release ${match[1]} is listed twice`);
      }
      seen.add(match[1]);
      release = {version: match[1], date: match[2] ?? '', sections: []};
      section = undefined;
      releases.push(release);
    } else if (!release) {
      // Preamble above the first release is for people reading the file.
    } else if (line.startsWith('### ')) {
      section = {title: line.slice(4).trim(), items: []};
      release.sections.push(section);
    } else if (line.startsWith('- ')) {
      if (!section) {
        return fail('list item appears before any "### " section heading');
      }
      section.items.push(line.slice(2).trim());
    } else if (/^\s+\S/.test(line) && section?.items.length) {
      section.items[section.items.length - 1] += ` ${line.trim()}`;
    } else if (line.trim()) {
      fail('only "## [version]", "### section" and "- item" lines are published');
    }
  });

  if (releases.length === 0) {
    throw new Error(`${source}: no "## [version]" release headings found`);
  }

  return releases;
}

export default function changelogPlugin(context: LoadContext): Plugin<ChangelogRelease[]> {
  const {siteDir, baseUrl, i18n} = context;
  const english = path.resolve(siteDir, '..', 'CHANGELOG.md');
  const localized = path.join(siteDir, 'i18n', `CHANGELOG.${i18n.currentLocale}.md`);

  return {
    name: 'nyaterm-changelog',

    getPathsToWatch() {
      return [english, localized];
    },

    async loadContent() {
      const file = await fs
        .access(localized)
        .then(() => localized)
        .catch(() => english);
      const markdown = await fs.readFile(file, 'utf8');
      return parseChangelog(markdown, path.relative(path.resolve(siteDir, '..'), file));
    },

    async contentLoaded({content, actions}) {
      const releases = await actions.createData('releases.json', JSON.stringify(content));
      actions.addRoute({
        path: `${baseUrl}changelog`,
        component: '@site/src/components/ChangelogPage/index.tsx',
        modules: {releases},
        exact: true,
      });
    },
  };
}
