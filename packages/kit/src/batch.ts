import * as moyu from './moyu';

const { TransformMask } = moyu;

let reactCommitActive = false;
let scopeDepth = 0;
const pendingUpdates = new Map<number, Record<string, any>>();

interface TransformBucket {
  ids: Uint32Array;
  values: Float32Array;
  count: number;
  stride: number;
}

const transformBuckets = new Map<number, TransformBucket>();
const tempValues = new Float32Array(12);

// Register synchronous barrier so reads/commands observe pending buffered updates.
moyu.setBeforeSyncOp(flushPropsBatch);

function isPropsBatching(): boolean {
  return reactCommitActive || scopeDepth > 0;
}

/**
 * Mark the start of a React reconciler commit phase.
 * If a previous commit aborted before `resetAfterCommit`, discard the stale flag
 * and flush any buffered updates so batching never gets stuck.
 */
export function beginReactCommitBatch() {
  if (reactCommitActive) {
    reactCommitActive = false;
    if (scopeDepth === 0) {
      flushPropsBatch();
    }
  }
  reactCommitActive = true;
}

export function endReactCommitBatch() {
  reactCommitActive = false;
  if (scopeDepth === 0) {
    flushPropsBatch();
  }
}

export function runInPropsBatch<T>(fn: () => T): T {
  scopeDepth += 1;
  try {
    return fn();
  } finally {
    scopeDepth -= 1;
    if (scopeDepth === 0 && !reactCommitActive) {
      flushPropsBatch();
    }
  }
}

export function enqueuePropsUpdate(nodeId: number, restProps: Record<string, any>) {
  if (!isPropsBatching()) {
    moyu.updateProps(nodeId, restProps);
    return;
  }

  const existing = pendingUpdates.get(nodeId);
  if (existing) {
    // Preserve sequential override semantics when a later update applies shorthand `scale`/`skew`.
    if ('scale' in restProps) {
      delete existing.scaleX;
      delete existing.scaleY;
    }
    if ('skew' in restProps) {
      delete existing.skewX;
      delete existing.skewY;
    }
    Object.assign(existing, restProps);
  } else {
    pendingUpdates.set(nodeId, { ...restProps });
  }
}

function isFiniteNumber(value: unknown): value is number {
  return typeof value === 'number' && Number.isFinite(value);
}

function isFinitePair(value: unknown): value is [number, number] {
  return Array.isArray(value) && value.length === 2 && isFiniteNumber(value[0]) && isFiniteNumber(value[1]);
}

/**
 * Classify a merged prop patch as a pure numeric transform update.
 * Returns the active bitmask (with packed values written to `tempValues`),
 * or `0` if any key requires the general `update_props` / `update_props_batch` path
 * (including `null` / `undefined` removals that trigger `Patch::Reset`).
 */
function tryPackTransform(props: Record<string, any>): number {
  let mask = 0;
  let x = 0;
  let y = 0;
  let scaleX = 0;
  let scaleY = 0;
  let rotation = 0;
  let skewX = 0;
  let skewY = 0;
  let anchorX = 0;
  let anchorY = 0;
  let pivotX = 0;
  let pivotY = 0;
  let opacity = 0;

  let hasScale = false;
  let scaleAll = 0;
  let hasSkew = false;
  let skewAll = 0;

  for (const key in props) {
    const val = props[key];
    switch (key) {
      case 'x':
        if (!isFiniteNumber(val)) return 0;
        mask |= TransformMask.X;
        x = val;
        break;
      case 'y':
        if (!isFiniteNumber(val)) return 0;
        mask |= TransformMask.Y;
        y = val;
        break;
      case 'scale':
        if (!isFiniteNumber(val)) return 0;
        hasScale = true;
        scaleAll = val;
        break;
      case 'scaleX':
        if (!isFiniteNumber(val)) return 0;
        mask |= TransformMask.ScaleX;
        scaleX = val;
        break;
      case 'scaleY':
        if (!isFiniteNumber(val)) return 0;
        mask |= TransformMask.ScaleY;
        scaleY = val;
        break;
      case 'rotation':
        if (!isFiniteNumber(val)) return 0;
        mask |= TransformMask.Rotation;
        rotation = val;
        break;
      case 'skew':
        if (!isFiniteNumber(val)) return 0;
        hasSkew = true;
        skewAll = val;
        break;
      case 'skewX':
        if (!isFiniteNumber(val)) return 0;
        mask |= TransformMask.SkewX;
        skewX = val;
        break;
      case 'skewY':
        if (!isFiniteNumber(val)) return 0;
        mask |= TransformMask.SkewY;
        skewY = val;
        break;
      case 'anchor':
        if (!isFinitePair(val)) return 0;
        mask |= TransformMask.AnchorX | TransformMask.AnchorY;
        anchorX = val[0];
        anchorY = val[1];
        break;
      case 'pivot':
        if (!isFinitePair(val)) return 0;
        mask |= TransformMask.PivotX | TransformMask.PivotY;
        pivotX = val[0];
        pivotY = val[1];
        break;
      case 'opacity':
        if (!isFiniteNumber(val)) return 0;
        mask |= TransformMask.Opacity;
        opacity = val;
        break;
      default:
        return 0;
    }
  }

  // Match `NodeBase::update_properties`: explicit axis props override shorthand.
  if (hasScale) {
    if ((mask & TransformMask.ScaleX) === 0) {
      mask |= TransformMask.ScaleX;
      scaleX = scaleAll;
    }
    if ((mask & TransformMask.ScaleY) === 0) {
      mask |= TransformMask.ScaleY;
      scaleY = scaleAll;
    }
  }
  if (hasSkew) {
    if ((mask & TransformMask.SkewX) === 0) {
      mask |= TransformMask.SkewX;
      skewX = skewAll;
    }
    if ((mask & TransformMask.SkewY) === 0) {
      mask |= TransformMask.SkewY;
      skewY = skewAll;
    }
  }

  if (mask === 0) {
    return 0;
  }

  let idx = 0;
  if (mask & TransformMask.X) tempValues[idx++] = x;
  if (mask & TransformMask.Y) tempValues[idx++] = y;
  if (mask & TransformMask.ScaleX) tempValues[idx++] = scaleX;
  if (mask & TransformMask.ScaleY) tempValues[idx++] = scaleY;
  if (mask & TransformMask.Rotation) tempValues[idx++] = rotation;
  if (mask & TransformMask.SkewX) tempValues[idx++] = skewX;
  if (mask & TransformMask.SkewY) tempValues[idx++] = skewY;
  if (mask & TransformMask.AnchorX) tempValues[idx++] = anchorX;
  if (mask & TransformMask.AnchorY) tempValues[idx++] = anchorY;
  if (mask & TransformMask.PivotX) tempValues[idx++] = pivotX;
  if (mask & TransformMask.PivotY) tempValues[idx++] = pivotY;
  if (mask & TransformMask.Opacity) tempValues[idx++] = opacity;

  return mask;
}

function countBits(n: number): number {
  let c = 0;
  let v = n;
  while (v !== 0) {
    v &= v - 1;
    c += 1;
  }
  return c;
}

function getTransformBucket(mask: number): TransformBucket {
  let bucket = transformBuckets.get(mask);
  if (!bucket) {
    const stride = countBits(mask);
    bucket = {
      ids: new Uint32Array(16),
      values: new Float32Array(16 * stride),
      count: 0,
      stride,
    };
    transformBuckets.set(mask, bucket);
  }
  return bucket;
}

function pushTransformEntry(bucket: TransformBucket, nodeId: number) {
  const index = bucket.count;
  if (index >= bucket.ids.length) {
    const nextCap = bucket.ids.length * 2;
    const nextIds = new Uint32Array(nextCap);
    nextIds.set(bucket.ids);
    bucket.ids = nextIds;

    const nextVals = new Float32Array(nextCap * bucket.stride);
    nextVals.set(bucket.values);
    bucket.values = nextVals;
  }

  bucket.ids[index] = nodeId;
  const base = index * bucket.stride;
  for (let i = 0; i < bucket.stride; i++) {
    bucket.values[base + i] = tempValues[i];
  }
  bucket.count = index + 1;
}

export function flushPropsBatch() {
  if (pendingUpdates.size === 0) {
    return;
  }

  const snapshot = Array.from(pendingUpdates.entries());
  pendingUpdates.clear();

  for (const bucket of transformBuckets.values()) {
    bucket.count = 0;
  }

  const generalEntries: Array<number | Record<string, any>> = [];
  let singleGeneralId = 0;
  let singleGeneralProps: Record<string, any> | null = null;
  let generalCount = 0;

  try {
    for (const [nodeId, props] of snapshot) {
      const mask = tryPackTransform(props);
      if (mask !== 0) {
        pushTransformEntry(getTransformBucket(mask), nodeId);
      } else if (generalCount === 0) {
        singleGeneralId = nodeId;
        singleGeneralProps = props;
        generalCount = 1;
      } else {
        if (generalCount === 1 && singleGeneralProps) {
          generalEntries.push(singleGeneralId, singleGeneralProps);
          singleGeneralProps = null;
        }
        generalEntries.push(nodeId, props);
        generalCount += 1;
      }
    }

    for (const [mask, bucket] of transformBuckets) {
      if (bucket.count > 0) {
        moyu.updateTransformsBatch(
          bucket.ids.subarray(0, bucket.count),
          bucket.values.subarray(0, bucket.count * bucket.stride),
          mask,
        );
      }
    }

    if (generalCount === 1 && singleGeneralProps) {
      moyu.updateProps(singleGeneralId, singleGeneralProps);
    } else if (generalCount > 1) {
      moyu.updatePropsBatch(generalEntries);
    }
  } finally {
    for (const bucket of transformBuckets.values()) {
      bucket.count = 0;
    }
  }
}
