import { createHost } from '@react-spring/animated';
import {
  Globals,
  addFluidObserver as observeFluidValue,
  colors,
  createStringInterpolator,
  removeFluidObserver as unobserveFluidValue,
} from '@react-spring/shared';
import { runInPropsBatch } from '../batch';
import type { Node as MoyuNode } from '../node';
import type { WithAnimated } from './animated';
import { primitives } from './primitives';

Globals.assign({
  createStringInterpolator,
  colors,
  frameLoop: 'always',
  requestAnimationFrame: (cb) => requestAnimationFrame(() => runInPropsBatch(cb)),
});

const host = createHost(primitives, {
  applyAnimatedValues(instance: MoyuNode, props) {
    instance.updateProps(props);
  },
});

export const animated = host.animated as WithAnimated;
export { animated as a };
export const addFluidObserver = observeFluidValue;
export const removeFluidObserver = unobserveFluidValue;

export * from './animated';
export * from '@react-spring/core';
