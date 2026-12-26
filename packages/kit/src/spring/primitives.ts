import type { JSX } from '../declaration';
export type Primitives = keyof JSX.IntrinsicElements;

export const primitives: Primitives[] = [
  'container',
  'vbox',
  'hbox',
  'rect',
  'sprite',
  'text',
  'clip',
  'filter',
  'backdrop',
  'animation',
  'video',
  'live2d',
  'spine',
];
