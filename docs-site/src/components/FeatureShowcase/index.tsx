// Adapted from Motty (https://github.com/t8y2/motty), Copyright 2026 Motty
// contributors, licensed under Apache-2.0; modified for NyaTerm.

import React, {useEffect, useRef, useState, type CSSProperties, type ReactNode} from 'react';
import clsx from 'clsx';
import Heading from '@theme/Heading';
import ThemedImage from '@theme/ThemedImage';
import {useBaseUrlUtils} from '@docusaurus/useBaseUrl';

import styles from './styles.module.css';

export type ShowcaseFeature = {
  id: string;
  label: string;
  title: string;
  description: string;
  bullets: string[];
  lightImage: string;
  darkImage: string;
};

// Every capture must share this size: a transition moves whole screens.
const CAPTURE_WIDTH = 1280;
const CAPTURE_HEIGHT = 800;

// The pinned tour needs room for the copy beside the window. Anything smaller,
// and anyone who asked for less motion, gets the plain list rendered on the server.
const LIVE_QUERY = '(min-width: 997px) and (min-height: 700px) and (prefers-reduced-motion: no-preference)';

function clamp(value: number): number {
  return Math.min(1, Math.max(0, value));
}

function navbarHeight(): number {
  return document.querySelector('.navbar')?.getBoundingClientRect().height ?? 60;
}

function renderCode(text: string): ReactNode[] {
  return text.split('`').map((part, index) => (index % 2 === 1 ? <code key={index}>{part}</code> : part));
}

function Capture({feature, alt = '', lazy = false}: {feature: ShowcaseFeature; alt?: string; lazy?: boolean}) {
  const {withBaseUrl} = useBaseUrlUtils();

  return (
    <ThemedImage
      sources={{light: withBaseUrl(feature.lightImage), dark: withBaseUrl(feature.darkImage)}}
      alt={alt}
      width={CAPTURE_WIDTH}
      height={CAPTURE_HEIGHT}
      loading={lazy ? 'lazy' : undefined}
      decoding="async"
    />
  );
}

function FeatureCopy({feature}: {feature: ShowcaseFeature}) {
  return (
    <>
      <Heading as="h3" className={styles.title}>
        {feature.title}
      </Heading>
      <p className={styles.description}>{feature.description}</p>
      <ul className={styles.bullets}>
        {feature.bullets.map((bullet) => (
          <li key={bullet}>{renderCode(bullet)}</li>
        ))}
      </ul>
    </>
  );
}

export default function FeatureShowcase({
  id,
  heading,
  features,
}: {
  id: string;
  heading: string;
  features: ShowcaseFeature[];
}): React.ReactElement {
  const sectionRef = useRef<HTMLElement>(null);
  const stageRef = useRef<HTMLDivElement>(null);
  const [live, setLive] = useState(false);
  const [current, setCurrent] = useState(0);
  const count = features.length;

  useEffect(() => {
    const query = window.matchMedia(LIVE_QUERY);
    const sync = () => setLive(query.matches);
    sync();
    query.addEventListener('change', sync);
    return () => query.removeEventListener('change', sync);
  }, []);

  useEffect(() => {
    const section = sectionRef.current;
    const stage = stageRef.current;
    if (!live || !section || !stage) {
      return;
    }

    const steps = Array.from(stage.querySelectorAll<HTMLElement>('[data-showcase-step]'));
    let frame = 0;

    const update = () => {
      frame = 0;
      const nav = navbarHeight();
      const top = section.getBoundingClientRect().top;

      // The window finishes standing up at 72% of the way to the line it pins
      // on, so it is already upright when the page appears to stop.
      const rise = top + window.scrollY - nav;
      const enter = rise > 0 ? clamp((1 - (top - nav) / rise) / 0.72) : 1;
      section.style.setProperty('--showcase-enter', enter.toFixed(4));

      // Each screen owns an equal share of the pinned scroll; the change to the
      // next one straddles the boundary between two shares.
      const travel = section.offsetHeight - stage.offsetHeight;
      const story = travel > 0 ? clamp((nav - top) / travel) * count : 0;
      steps.forEach((step, index) => {
        const linear = clamp((story - index - 0.75) / 0.5);
        const eased = linear * linear * (3 - 2 * linear);
        step.style.setProperty('--showcase-t', eased.toFixed(4));
        step.toggleAttribute('data-on', eased > 0);
      });
      setCurrent(Math.min(count - 1, Math.floor(story)));
    };

    const schedule = () => {
      if (!frame) {
        frame = requestAnimationFrame(update);
      }
    };

    update();
    window.addEventListener('scroll', schedule, {passive: true});
    window.addEventListener('resize', schedule);
    window.addEventListener('load', schedule);

    return () => {
      window.removeEventListener('scroll', schedule);
      window.removeEventListener('resize', schedule);
      window.removeEventListener('load', schedule);
      if (frame) {
        cancelAnimationFrame(frame);
      }
      section.style.removeProperty('--showcase-enter');
    };
  }, [live, count]);

  const scrollToFeature = (index: number) => {
    const section = sectionRef.current;
    const stage = stageRef.current;
    if (!section || !stage) {
      return;
    }

    const start = section.getBoundingClientRect().top + window.scrollY - navbarHeight();
    const travel = section.offsetHeight - stage.offsetHeight;
    window.scrollTo({top: start + (travel * (index + 0.5)) / count, behavior: 'smooth'});
  };

  return (
    <section
      ref={sectionRef}
      id={id}
      className={clsx(styles.section, live && styles.live)}
      style={{'--showcase-count': count} as CSSProperties}>
      {live ? (
        <div ref={stageRef} className={clsx('container', styles.stage)}>
          <div className={styles.captions}>
            <Heading as="h2" className={styles.eyebrow}>
              {heading}
            </Heading>
            <ol className={styles.steps}>
              {features.map((feature, index) => (
                <li
                  key={feature.id}
                  className={styles.stepItem}
                  data-current={index === current ? '' : undefined}>
                  <button
                    type="button"
                    className={styles.stepToggle}
                    aria-expanded={index === current}
                    onClick={() => scrollToFeature(index)}>
                    <span className={styles.stepIndex}>{String(index + 1).padStart(2, '0')}</span>
                    {feature.label}
                  </button>
                  <div className={styles.stepBody}>
                    <div className={styles.stepBodyInner}>
                      <FeatureCopy feature={feature} />
                    </div>
                  </div>
                </li>
              ))}
            </ol>
          </div>

          <div className={styles.visual} aria-hidden="true">
            <div className={clsx(styles.frame, styles.window)}>
              <div className={styles.screen}>
                <Capture feature={features[0]} />
                {features.slice(1).map((feature, index) => (
                  <div key={feature.id} className={styles.step} data-showcase-step>
                    <div className={clsx(styles.layer, styles.pushOld)}>
                      <Capture feature={features[index]} />
                    </div>
                    <div className={clsx(styles.layer, styles.pushNew)}>
                      <Capture feature={feature} />
                    </div>
                  </div>
                ))}
              </div>
            </div>
          </div>
        </div>
      ) : (
        <div className="container">
          <Heading as="h2" className={styles.listTitle}>
            {heading}
          </Heading>
          <div className={styles.list}>
            {features.map((feature) => (
              <article key={feature.id} className={styles.listItem}>
                <div>
                  <span className={styles.eyebrow}>{feature.label}</span>
                  <FeatureCopy feature={feature} />
                </div>
                <div className={clsx(styles.frame, styles.shot)}>
                  <Capture feature={feature} alt={feature.title} lazy />
                </div>
              </article>
            ))}
          </div>
        </div>
      )}
    </section>
  );
}
