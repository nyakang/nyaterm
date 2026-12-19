import React from 'react';
import clsx from 'clsx';
import Link from '@docusaurus/Link';
import Translate, {translate} from '@docusaurus/Translate';

import {getPackageLabel, packageKeys, useDetectedPlatform, useLatestRelease} from './release';

import styles from './styles.module.css';

const menuKeys = packageKeys.filter((key) => !key.endsWith('-msi'));

export default function DownloadButton(): React.ReactElement {
  const release = useLatestRelease();
  const platformKey = useDetectedPlatform();
  const packages = release.status === 'ready' ? release.data.packages : {};
  const recommended = packages[platformKey];
  const className = clsx('button button--lg', styles.primary);
  const label = (
    <>
      <Translate>下载</Translate>
      <span className={styles.platform}>{getPackageLabel(platformKey)}</span>
    </>
  );

  return (
    <div className={styles.group}>
      {recommended ? (
        <a className={className} href={recommended.url}>
          {label}
        </a>
      ) : (
        <Link className={className} to="/download">
          {label}
        </Link>
      )}
      <details className={styles.menu}>
        <summary className={styles.menuToggle} aria-label={translate({message: '选择下载平台'})}>
          <span />
        </summary>
        <div className={styles.menuList}>
          {menuKeys.map((key) => {
            const item = packages[key];
            return item ? (
              <a key={key} className={styles.menuItem} href={item.url}>
                {getPackageLabel(key)}
              </a>
            ) : null;
          })}
          <Link className={clsx(styles.menuItem, styles.menuAll)} to="/download">
            <Translate>全部安装包与校验值</Translate>
          </Link>
        </div>
      </details>
    </div>
  );
}
