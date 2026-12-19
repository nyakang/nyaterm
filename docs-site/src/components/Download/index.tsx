import React, {useEffect, useRef} from 'react';
import clsx from 'clsx';
import Link from '@docusaurus/Link';
import Translate, {translate} from '@docusaurus/Translate';

import {getPackageLabel, packageKeys, useDetectedPlatform, useLatestRelease} from './release';

import styles from './styles.module.css';

const menuKeys = packageKeys.filter((key) => !key.endsWith('-msi'));

export default function DownloadButton({menuAbove = false}: {menuAbove?: boolean}): React.ReactElement {
  const release = useLatestRelease();
  const platformKey = useDetectedPlatform();
  const packages = release.status === 'ready' ? release.data.packages : {};
  const recommended = packages[platformKey];
  const className = clsx('button button--lg', styles.primary);
  const menuRef = useRef<HTMLDetailsElement>(null);

  useEffect(() => {
    const close = (event: PointerEvent | KeyboardEvent) => {
      const menu = menuRef.current;
      if (!menu?.open) {
        return;
      }

      if (event instanceof KeyboardEvent ? event.key === 'Escape' : !menu.contains(event.target as Node)) {
        menu.open = false;
      }
    };

    document.addEventListener('pointerdown', close);
    document.addEventListener('keydown', close);
    return () => {
      document.removeEventListener('pointerdown', close);
      document.removeEventListener('keydown', close);
    };
  }, []);
  const label = (
    <>
      <Translate>下载</Translate>
      <span className={styles.platform}>{getPackageLabel(platformKey)}</span>
    </>
  );

  return (
    <div className={styles.group}>
      {recommended ? (
        <a className={className} href={recommended}>
          {label}
        </a>
      ) : (
        <Link className={className} to="/download">
          {label}
        </Link>
      )}
      <details ref={menuRef} className={styles.menu}>
        <summary className={styles.menuToggle} aria-label={translate({message: '选择下载平台'})}>
          <span />
        </summary>
        <div className={clsx(styles.menuList, menuAbove && styles.menuListAbove)}>
          {menuKeys.map((key) => {
            const item = packages[key];
            return item ? (
              <a key={key} className={styles.menuItem} href={item}>
                {getPackageLabel(key)}
              </a>
            ) : null;
          })}
          <Link className={clsx(styles.menuItem, styles.menuAll)} to="/download">
            <Translate>全部安装包</Translate>
          </Link>
        </div>
      </details>
    </div>
  );
}
