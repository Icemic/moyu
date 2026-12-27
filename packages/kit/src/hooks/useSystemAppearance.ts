import { useEffect, useState } from 'react';
import { addEventListener } from '../events';
import { getSystemAppearance, type SystemAppearance, type SystemTheme } from '../system';

const DEFAULT_APPEARANCE: SystemAppearance = { theme: null, accentColor: null };

let currentAppearance: SystemAppearance = DEFAULT_APPEARANCE;
let hasQueried = false;
let refreshSequence = 0;
const subscribers = new Set<(value: SystemAppearance) => void>();
let uninstall: (() => void) | null = null;

function normalizeAppearance(raw: unknown): SystemAppearance {
  if (!raw || typeof raw !== 'object') {
    return DEFAULT_APPEARANCE;
  }
  const record = raw as Record<string, unknown>;
  const theme: SystemTheme | null = record.theme === 'light' || record.theme === 'dark' ? record.theme : null;
  const accentColor = typeof record.accentColor === 'string' ? record.accentColor : null;
  return { theme, accentColor };
}

function applyAppearance(next: SystemAppearance) {
  if (currentAppearance.theme === next.theme && currentAppearance.accentColor === next.accentColor) {
    return;
  }
  currentAppearance = next;
  for (const notify of [...subscribers]) {
    notify(next);
  }
}

function handleAppearanceEvent(event: unknown) {
  // Bump the sequence so an earlier in-flight query cannot overwrite this push event.
  refreshSequence += 1;
  hasQueried = true;
  applyAppearance(normalizeAppearance(event));
}

function refreshSystemAppearance() {
  const sequence = ++refreshSequence;
  void getSystemAppearance()
    .then((next) => {
      if (sequence !== refreshSequence) {
        return;
      }
      hasQueried = true;
      applyAppearance(next);
    })
    .catch(() => {
      // Leave the cached appearance unchanged if the host does not support the command yet.
    });
}

function install() {
  if (uninstall) {
    return;
  }

  const cleanups = [
    addEventListener('systemAppearanceChanged', handleAppearanceEvent),
    addEventListener('ready', refreshSystemAppearance),
  ];

  if (!hasQueried) {
    refreshSystemAppearance();
  }

  uninstall = () => {
    for (const cleanup of cleanups) {
      cleanup();
    }
    uninstall = null;
  };
}

/**
 * Shared subscription for the operating system color scheme (`light` / `dark`) and accent color.
 *
 * Updates arrive live via `systemAppearanceChanged` and refresh on engine `ready`.
 */
export function useSystemAppearance(): SystemAppearance {
  const [appearance, setAppearance] = useState<SystemAppearance>(() => currentAppearance);

  useEffect(() => {
    subscribers.add(setAppearance);
    setAppearance(currentAppearance);
    install();

    return () => {
      subscribers.delete(setAppearance);
      if (subscribers.size === 0) {
        uninstall?.();
      }
    };
  }, []);

  return appearance;
}
