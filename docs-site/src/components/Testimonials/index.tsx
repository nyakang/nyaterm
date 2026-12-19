import React, {type CSSProperties} from 'react';
import clsx from 'clsx';
import useBaseUrl from '@docusaurus/useBaseUrl';
import useDocusaurusContext from '@docusaurus/useDocusaurusContext';

import {testimonials, type Testimonial} from './data';

import styles from './styles.module.css';

type Language = 'zh' | 'en';

function Card({testimonial, language, hidden}: {testimonial: Testimonial; language: Language; hidden: boolean}) {
  const avatar = useBaseUrl(`/img/avatars/${testimonial.avatar}`);
  const author = (
    <>
      <img src={avatar} alt="" width={40} height={40} loading="lazy" decoding="async" />
      <span>{testimonial.author}</span>
    </>
  );

  return (
    <figure className={styles.card}>
      <figcaption>
        {testimonial.source ? (
          <a
            className={styles.author}
            href={testimonial.source}
            target="_blank"
            rel="noopener noreferrer"
            tabIndex={hidden ? -1 : undefined}>
            {author}
          </a>
        ) : (
          <span className={styles.author}>{author}</span>
        )}
      </figcaption>
      <blockquote className={styles.quote}>“{testimonial[language]}”</blockquote>
    </figure>
  );
}

function Row({
  items,
  language,
  reverse,
  secondsPerCard,
}: {
  items: Testimonial[];
  language: Language;
  reverse: boolean;
  secondsPerCard: number;
}) {
  // The second copy makes the loop seamless; it is hidden from assistive
  // technology and keyboard focus so every quote is reached exactly once.
  const group = (hidden: boolean) => (
    <div className={styles.group} aria-hidden={hidden || undefined}>
      {items.map((testimonial) => (
        <Card key={testimonial.avatar} testimonial={testimonial} language={language} hidden={hidden} />
      ))}
    </div>
  );

  return (
    <div
      className={clsx(styles.marquee, reverse && styles.marqueeReverse)}
      style={{'--marquee-duration': `${items.length * secondsPerCard}s`} as CSSProperties}>
      <div className={styles.track}>
        {group(false)}
        {group(true)}
      </div>
    </div>
  );
}

export default function Testimonials(): React.ReactElement {
  const {i18n} = useDocusaurusContext();
  const language: Language = i18n.currentLocale === 'en' ? 'en' : 'zh';
  const middle = Math.ceil(testimonials.length / 2);

  return (
    <div className={styles.wall}>
      <Row items={testimonials.slice(0, middle)} language={language} reverse={false} secondsPerCard={14} />
      <Row items={testimonials.slice(middle)} language={language} reverse secondsPerCard={16} />
    </div>
  );
}
