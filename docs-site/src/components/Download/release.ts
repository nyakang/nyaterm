import {useEffect, useState} from 'react';
import {translate} from '@docusaurus/Translate';

export type PackageKey =
  | 'windows-x86_64'
  | 'windows-aarch64'
  | 'windows-x86_64-msi'
  | 'windows-aarch64-msi'
  | 'windows-x86_64-portable'
  | 'windows-aarch64-portable'
  | 'darwin-aarch64'
  | 'darwin-x86_64'
  | 'linux-x86_64'
  | 'linux-aarch64';

export type ReleasePackage = {
  url: string;
  sha256?: string;
};

export type LatestRelease = {
  version: string;
  date?: string;
  packages: Partial<Record<PackageKey, ReleasePackage>>;
};

export type Remote<T> = {status: 'loading'} | {status: 'failed'} | {status: 'ready'; data: T};

export const releasesUrl = 'https://github.com/nyakang/nyaterm/releases';

export const packageKeys: PackageKey[] = [
  'windows-x86_64',
  'windows-aarch64',
  'windows-x86_64-msi',
  'windows-aarch64-msi',
  'windows-x86_64-portable',
  'windows-aarch64-portable',
  'darwin-aarch64',
  'darwin-x86_64',
  'linux-x86_64',
  'linux-aarch64',
];

const downloadOrigin = 'https://downloads.nyaterm.app';

// downloads.json is intentionally separate from latest.json. The latter remains a
// signed Tauri updater bridge for installed pre-GPUI releases.
const manifestUrl = `${downloadOrigin}/downloads.json`;

// The manifest is fetched without a signature check, so it is reduced to
// validated display values and links are kept only for the official host.
function parseRelease(document: unknown): LatestRelease {
  const {version, pub_date: date, platforms} = (document ?? {}) as Record<string, unknown>;
  if (typeof version !== 'string' || !/^\d+\.\d+\.\d+$/.test(version)) {
    throw new Error('Download manifest has no valid version');
  }

  const packages: LatestRelease['packages'] = {};
  for (const key of packageKeys) {
    const {url, sha256} = ((platforms as Record<string, unknown> | null)?.[key] ?? {}) as Record<string, unknown>;
    if (typeof url !== 'string' || !url.startsWith(`${downloadOrigin}/`)) {
      continue;
    }

    packages[key] = {
      url,
      sha256: typeof sha256 === 'string' && /^[0-9a-f]{64}$/.test(sha256) ? sha256 : undefined,
    };
  }

  return {
    version,
    date: typeof date === 'string' && /^\d{4}-\d{2}-\d{2}/.test(date) ? date.slice(0, 10) : undefined,
    packages,
  };
}

export function useLatestRelease(): Remote<LatestRelease> {
  const [release, setRelease] = useState<Remote<LatestRelease>>({status: 'loading'});

  useEffect(() => {
    const controller = new AbortController();

    fetch(manifestUrl, {signal: controller.signal})
      .then((response) => {
        if (!response.ok) {
          throw new Error(`Failed to fetch latest download manifest: ${response.status}`);
        }

        return response.json() as Promise<unknown>;
      })
      .then((document) => {
        setRelease({status: 'ready', data: parseRelease(document)});
      })
      .catch((error: unknown) => {
        if (error instanceof DOMException && error.name === 'AbortError') {
          return;
        }

        console.warn('Failed to load latest download manifest.', error);
        setRelease({status: 'failed'});
      });

    return () => controller.abort();
  }, []);

  return release;
}

function detectPlatform(): PackageKey {
  const platform = navigator.platform.toLowerCase();
  const userAgent = navigator.userAgent.toLowerCase();

  if (platform.includes('mac') || userAgent.includes('mac os')) {
    return 'darwin-x86_64';
  }

  if (platform.includes('linux') || userAgent.includes('linux')) {
    return 'linux-x86_64';
  }

  return 'windows-x86_64';
}

function getPlatformKeyFromHints(os: string, architecture: string): PackageKey {
  const isArm = architecture.includes('arm') || architecture.includes('aarch64');

  if (os.includes('mac')) {
    return isArm ? 'darwin-aarch64' : 'darwin-x86_64';
  }

  if (os.includes('linux')) {
    return isArm ? 'linux-aarch64' : 'linux-x86_64';
  }

  return isArm && os.includes('win') ? 'windows-aarch64' : 'windows-x86_64';
}

export function useDetectedPlatform(): PackageKey {
  const [platformKey, setPlatformKey] = useState<PackageKey>('windows-x86_64');

  useEffect(() => {
    setPlatformKey(detectPlatform());

    const userAgentData = (
      navigator as Navigator & {
        userAgentData?: {
          platform?: string;
          getHighEntropyValues?: (hints: string[]) => Promise<{architecture?: string; platform?: string}>;
        };
      }
    ).userAgentData;

    userAgentData
      ?.getHighEntropyValues?.(['architecture', 'platform'])
      .then((values) => {
        const detectedOs = values.platform?.toLowerCase() ?? userAgentData.platform?.toLowerCase() ?? '';
        if (detectedOs) {
          setPlatformKey(getPlatformKeyFromHints(detectedOs, values.architecture?.toLowerCase() ?? ''));
        }
      })
      .catch(() => {
        // The synchronous detector above is sufficient when high entropy hints are unavailable.
      });
  }, []);

  return platformKey;
}

export function getPackageLabel(key: PackageKey): string {
  switch (key) {
    case 'windows-x86_64':
      return translate({message: 'Windows x86_64'});
    case 'windows-aarch64':
      return translate({message: 'Windows ARM64'});
    case 'windows-x86_64-msi':
      return translate({message: 'Windows x86_64 MSI'});
    case 'windows-aarch64-msi':
      return translate({message: 'Windows ARM64 MSI'});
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
  }
}
