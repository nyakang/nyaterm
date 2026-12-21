import React, {type ReactNode} from 'react';
import Heading from '@theme/Heading';

import styles from './styles.module.css';

export default function PageHero({
  eyebrow,
  title,
  children,
  actions,
}: {
  eyebrow?: ReactNode;
  title: ReactNode;
  children: ReactNode;
  actions?: ReactNode;
}): React.ReactElement {
  return (
    <header className={styles.hero}>
      <div className="container">
        <div className={styles.inner}>
          {eyebrow && <span className={styles.eyebrow}>{eyebrow}</span>}
          <Heading as="h1" className={styles.title}>
            {title}
          </Heading>
          <p className={styles.description}>{children}</p>
          {actions && <div className={styles.actions}>{actions}</div>}
        </div>
      </div>
    </header>
  );
}
