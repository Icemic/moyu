import { useEffect, useState } from 'react';
import { addEventListener } from '../events';
import { getStageSize, type StageSize } from '../utils';

/**
 * Shared subscription for the engine's current logical stage size.
 *
 * When `stageSize` is `"auto"`, resizing the window updates the stage dimensions
 * and re-renders subscribers. When `stageSize` is fixed (`"<width>x<height>"`),
 * the returned dimensions remain stable across window resizes unless scaleFactor changes.
 */
let currentStageSize: StageSize | null = null;
const subscribers = new Set<(value: StageSize) => void>();
let uninstall: (() => void) | null = null;

function readStageSize(): StageSize {
  const next = getStageSize();
  if (
    currentStageSize &&
    currentStageSize.width === next.width &&
    currentStageSize.height === next.height &&
    currentStageSize.scaleFactor === next.scaleFactor
  ) {
    return currentStageSize;
  }
  currentStageSize = next;
  return next;
}

function refreshStageSize() {
  const prev = currentStageSize;
  const next = readStageSize();
  if (prev === next) {
    return;
  }
  for (const notify of [...subscribers]) {
    notify(next);
  }
}

function install() {
  if (uninstall) {
    return;
  }

  const cleanups = [addEventListener('resize', refreshStageSize), addEventListener('ready', refreshStageSize)];

  uninstall = () => {
    for (const cleanup of cleanups) {
      cleanup();
    }
    uninstall = null;
  };
}

export function useStageSize(): StageSize {
  const [size, setSize] = useState<StageSize>(() => readStageSize());

  useEffect(() => {
    subscribers.add(setSize);
    setSize(readStageSize());
    install();

    return () => {
      subscribers.delete(setSize);
      if (subscribers.size === 0) {
        uninstall?.();
      }
    };
  }, []);

  return size;
}
