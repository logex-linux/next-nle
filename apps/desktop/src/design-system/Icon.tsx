/** 16px line icon set (1.5px stroke, currentColor). One family, used everywhere. */
import type { SVGProps } from 'react';

const paths = {
  play: 'M5 3.5v9l7.5-4.5z',
  pause: 'M5 3.5v9M11 3.5v9',
  stepBack: 'M11.5 4L6.5 8l5 4M4.5 4v8',
  stepForward: 'M4.5 4l5 4-5 4M11.5 4v8',
  skipStart: 'M3.5 3.5v9M12.5 4L7 8l5.5 4z',
  skipEnd: 'M12.5 3.5v9M3.5 4L9 8l-5.5 4z',
  loop: 'M3 7.5V6.5a2 2 0 0 1 2-2h7.5M10.5 2.5l2 2-2 2M13 8.5v1a2 2 0 0 1-2 2H3.5M5.5 13.5l-2-2 2-2',
  undo: 'M6 4.5L3 7.5l3 3M3.5 7.5h6a3.5 3.5 0 0 1 0 7H7',
  redo: 'M10 4.5l3 3-3 3M12.5 7.5h-6a3.5 3.5 0 0 0 0 7H9',
  magnet: 'M4 2.5v5a4 4 0 0 0 8 0v-5M4 5.5h2.5M9.5 5.5H12M6.5 2.5v5a1.5 1.5 0 0 0 3 0v-5',
  grid: 'M2.5 5.83h11M2.5 10.17h11M5.83 2.5v11M10.17 2.5v11',
  safe: 'M2.5 4.5V2.5h2M11.5 2.5h2v2M13.5 11.5v2h-2M4.5 13.5h-2v-2M5 5h6v6H5z',
  zoomIn: 'M7 4.5v5M4.5 7h5M7 12A5 5 0 1 0 7 2a5 5 0 0 0 0 10zM10.6 10.6l3 3',
  zoomOut: 'M4.5 7h5M7 12A5 5 0 1 0 7 2a5 5 0 0 0 0 10zM10.6 10.6l3 3',
  fit: 'M2.5 6V2.5H6M10 2.5h3.5V6M13.5 10v3.5H10M6 13.5H2.5V10',
  film: 'M2.5 3.5h11v9h-11zM5 3.5v9M11 3.5v9M2.5 6h2.5M2.5 10h2.5M11 6h2.5M11 10h2.5',
  audio: 'M3 6.5v3M5.5 4.5v7M8 2.5v11M10.5 5v6M13 7v2',
  captions: 'M2.5 3.5h11v9h-11zM5 7h2.5M9 7h2M5 9.5h6',
  motion: 'M2.5 12.5C5 12.5 5.5 3.5 8 3.5s3 9 5.5 9',
  sfx: 'M3 9.5h2l3 3v-9l-3 3H3zM10.5 6a3 3 0 0 1 0 4M12 4.5a5 5 0 0 1 0 7',
  layers: 'M8 2.5l5.5 3L8 8.5 2.5 5.5zM2.5 8L8 11l5.5-3M2.5 10.5L8 13.5l5.5-3',
  lock: 'M4.5 7.5h7v6h-7zM6 7.5V5.5a2 2 0 0 1 4 0v2',
  unlock: 'M4.5 7.5h7v6h-7zM6 7.5V5.5a2 2 0 0 1 3.9-.6',
  speaker: 'M3 6.5h2l3-3v9l-3-3H3zM11 6a3 3 0 0 1 0 4',
  speakerOff: 'M3 6.5h2l3-3v9l-3-3H3zM10.5 6.5l3 3M13.5 6.5l-3 3',
  search: 'M7 12A5 5 0 1 0 7 2a5 5 0 0 0 0 10zM10.6 10.6l3 3',
  plus: 'M8 3.5v9M3.5 8h9',
  upload: 'M8 10.5v-8M5 5.5l3-3 3 3M2.5 10.5v3h11v-3',
  export: 'M8 2.5v8M5 7.5l3 3 3-3M2.5 10.5v3h11v-3',
  sun: 'M8 10.5a2.5 2.5 0 1 0 0-5 2.5 2.5 0 0 0 0 5zM8 1.5v1.5M8 13v1.5M1.5 8H3M13 8h1.5M3.4 3.4l1 1M11.6 11.6l1 1M3.4 12.6l1-1M11.6 4.4l1-1',
  moon: 'M13 9.5A5.5 5.5 0 0 1 6.5 3a5.5 5.5 0 1 0 6.5 6.5z',
  monitor: 'M2.5 3.5h11v7.5h-11zM6 13.5h4M8 11v2.5',
  check: 'M3.5 8.5l3 3 6-7',
  close: 'M4 4l8 8M12 4l-8 8',
  warning: 'M8 2.5l6 10.5H2zM8 6.5v3M8 11.3v.2',
  link: 'M7 9a2.5 2.5 0 0 0 3.5 0l2-2A2.5 2.5 0 0 0 9 3.5l-.7.7M9 7a2.5 2.5 0 0 0-3.5 0l-2 2A2.5 2.5 0 0 0 7 12.5l.7-.7',
  sheet: 'M2.5 2.5h4.5v4.5H2.5zM9 2.5h4.5v4.5H9zM2.5 9h4.5v4.5H2.5zM9 9h4.5v4.5H9z',
  chevronDown: 'M4.5 6.5L8 10l3.5-3.5',
  chevronRight: 'M6.5 4.5L10 8l-3.5 3.5',
  dot: 'M8 9.5a1.5 1.5 0 1 0 0-3 1.5 1.5 0 0 0 0 3z',
  anchor: 'M8 2.5v11M4.5 4.5h7M3 10a5 5 0 0 0 10 0',
  trash: 'M3 4.5h10M6.5 4.5V3h3v1.5M4.5 4.5l.5 9h6l.5-9',
  cpu: 'M4.5 4.5h7v7h-7zM6.5 2v2.5M9.5 2v2.5M6.5 11.5V14M9.5 11.5V14M2 6.5h2.5M2 9.5h2.5M11.5 6.5H14M11.5 9.5H14',
  folder: 'M2 4.5V12.5h12V6H8L6.5 4.5z',
  save: 'M3 2.5h8l2.5 2.5v8.5H3zM5.5 2.5v3.5h5V2.5M5.5 13.5V9.5h5v4',
  refresh: 'M13 8a5 5 0 1 1-1.5-3.6M13 2.5v3h-3',
  target: 'M8 13.5a5.5 5.5 0 1 0 0-11 5.5 5.5 0 0 0 0 11zM8 10.5a2.5 2.5 0 1 0 0-5 2.5 2.5 0 0 0 0 5zM8 1v2M8 13v2M1 8h2M13 8h2',
  wand: 'M3 13l7-7M9 3.5l.5 1.5 1.5.5-1.5.5L9 7.5 8.5 6 7 5.5 8.5 5zM12.5 8l.3.9.9.3-.9.3-.3.9-.3-.9-.9-.3.9-.3z',
} as const;

export type IconName = keyof typeof paths;

export function Icon({ name, size = 16, ...rest }: { name: IconName; size?: number } & SVGProps<SVGSVGElement>) {
  const filled = name === 'play' || name === 'dot';
  return (
    <svg
      width={size}
      height={size}
      viewBox="0 0 16 16"
      fill={filled ? 'currentColor' : 'none'}
      stroke={filled ? 'none' : 'currentColor'}
      strokeWidth={1.5}
      strokeLinecap="round"
      strokeLinejoin="round"
      aria-hidden="true"
      focusable="false"
      {...rest}
    >
      <path d={paths[name]} />
    </svg>
  );
}
