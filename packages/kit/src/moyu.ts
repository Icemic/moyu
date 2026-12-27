import type { Command, MaybePromise } from './commands';
import type { MoyuEvent } from './events';

declare const moyu: {
  pushCommand: (name: string, args: any[], callback?: (...args: any[]) => void) => any;
  executeNodeCommand: (nodeId: number, payload: Command) => MaybePromise;
  executePluginCommand: (pluginName: string, payload: Command) => MaybePromise;
  [key: string]: (...args: any[]) => any;
};

declare global {
  interface Window {
    moyu: any;
  }

  // eslint-disable-next-line no-var
  var __moyu_receive_event: (event: MoyuEvent) => void;
  // eslint-disable-next-line no-var
  var __moyu_eval_sandbox: (code: string) => any;
}

export function createInstance(nodeType: string, label: string | undefined, props: Record<string, any>) {
  let node_id = 0;
  const ret: number = moyu.pushCommand('create_instance', [nodeType, label, props], (id: number) => {
    node_id = id;
  });
  if (ret) {
    return ret;
  }
  return node_id;
}

export function destroyInstance(nodeId: number) {
  moyu.pushCommand('destroy_instance', [nodeId]);
}

export function addChild(nodeId: number, childNodeId: number) {
  moyu.pushCommand('add_child', [nodeId, childNodeId]);
}

export function insertChild(nodeId: number, index: number, childNodeId: number) {
  moyu.pushCommand('insert_child', [nodeId, index, childNodeId]);
}

export function insertChildBefore(nodeId: number, beforeChildNodeId: number, childNodeId: number) {
  moyu.pushCommand('insert_child_before', [nodeId, beforeChildNodeId, childNodeId]);
}

export function removeChildAt(nodeId: number, index: number) {
  moyu.pushCommand('remove_child_at', [nodeId, index]);
}

export function removeChild(nodeId: number, childNodeId: number) {
  moyu.pushCommand('remove_child', [nodeId, childNodeId]);
}

let beforeSyncOp: (() => void) | null = null;

/**
 * Register a flush callback invoked before synchronous bridge reads/commands
 * so callers never observe stale buffered property updates.
 */
export function setBeforeSyncOp(fn: () => void) {
  beforeSyncOp = fn;
}

export const TransformMask = {
  X: 1 << 0,
  Y: 1 << 1,
  ScaleX: 1 << 2,
  ScaleY: 1 << 3,
  Rotation: 1 << 4,
  SkewX: 1 << 5,
  SkewY: 1 << 6,
  AnchorX: 1 << 7,
  AnchorY: 1 << 8,
  PivotX: 1 << 9,
  PivotY: 1 << 10,
  Opacity: 1 << 11,
} as const;

export function updateProps(nodeId: number, props: Record<string, any>) {
  moyu.pushCommand('update_props', [nodeId, props]);
}

/**
 * Batch-update arbitrary props across multiple nodes in a single bridge call.
 * `entries` is a flat array of `[nodeId0, props0, nodeId1, props1, ...]`.
 */
export function updatePropsBatch(entries: Array<number | Record<string, any>>) {
  if (entries.length === 0) {
    return;
  }
  moyu.pushCommand('update_props_batch', [entries]);
}

/**
 * Fast-path batch update for numeric transform/opacity fields packed in TypedArrays.
 * `values` stores the fields enabled by `mask` in bit order (`X`, `Y`, `ScaleX`, `ScaleY`, `Rotation`, `Opacity`).
 */
export function updateTransformsBatch(ids: Uint32Array, values: Float32Array, mask: number) {
  if (ids.length === 0 || mask === 0) {
    return;
  }
  moyu.pushCommand('update_transforms_batch', [ids, values, mask]);
}

export interface NodeBounds {
  x: number;
  y: number;
  width: number;
  height: number;
}

export function getNodeBounds(nodeId: number): NodeBounds {
  beforeSyncOp?.();
  return moyu.pushCommand('get_node_bounds', [nodeId]) as NodeBounds;
}

export function focusEditable(nodeId: number) {
  beforeSyncOp?.();
  moyu.pushCommand('focus_editable', [nodeId]);
}

export function blurEditable(nodeId: number) {
  beforeSyncOp?.();
  moyu.pushCommand('blur_editable', [nodeId]);
}

export function executeNodeCommand(nodeId: number, payload: Command): MaybePromise {
  beforeSyncOp?.();
  return moyu.executeNodeCommand(nodeId, payload);
}

export function executePluginCommand(pluginName: string, payload: Command): MaybePromise {
  return moyu.executePluginCommand(pluginName, payload);
}
