import {
  createContext,
  useCallback,
  useContext,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  useSyncExternalStore,
  type ReactNode,
} from 'react';
import type { KeyboardEvent } from '../events/keyboard';
import { addEventListener } from '../events/listener';
import { useStageSize } from '../hooks/useStageSize';
import { Node } from '../node';
import { createPortal } from '../react';

const DEFAULT_HOST = 'default';
const DEFAULT_Z_INDEX = 10000;

export interface ClampToStageOptions {
  x: number;
  y: number;
  width: number;
  height: number;
  stageWidth: number;
  stageHeight: number;
  margin?: number;
}

export interface ClampedPosition {
  x: number;
  y: number;
}

export function clampToStage({
  x,
  y,
  width,
  height,
  stageWidth,
  stageHeight,
  margin = 8,
}: ClampToStageOptions): ClampedPosition {
  const maxX = Math.max(margin, stageWidth - width - margin);
  const maxY = Math.max(margin, stageHeight - height - margin);
  return {
    x: Math.max(margin, Math.min(maxX, x)),
    y: Math.max(margin, Math.min(maxY, y)),
  };
}

interface PortalStore {
  setHostNode: (name: string, node: Node | null) => void;
  subscribeHost: (name: string, listener: () => void) => () => void;
  getHostNode: (name: string) => Node | null;
  registerEscape: (id: string, onDismiss: () => void) => void;
  unregisterEscape: (id: string) => void;
  dismissTopmostEscape: () => boolean;
}

function createPortalStore(options?: { autoEscapeListener?: boolean }): PortalStore {
  const hosts = new Map<string, Node>();
  const hostListeners = new Map<string, Set<() => void>>();
  // Map preserves insertion order so iterating from the end yields LIFO Escape handling.
  const escapeEntries = new Map<string, () => void>();
  const autoEscapeListener = options?.autoEscapeListener ?? false;
  let removeKeydownListener: (() => void) | null = null;

  const dismissTopmostEscape = () => {
    const handlers = [...escapeEntries.values()];
    const topmost = handlers[handlers.length - 1];
    if (!topmost) {
      return false;
    }
    topmost();
    return true;
  };

  const syncEscapeListener = () => {
    if (!autoEscapeListener) {
      return;
    }
    if (escapeEntries.size > 0 && !removeKeydownListener) {
      removeKeydownListener = addEventListener('keydown', (event: unknown) => {
        const keyEvent = event as KeyboardEvent;
        if (!keyEvent || keyEvent.defaultPrevented || keyEvent.key !== 'Escape') {
          return;
        }
        if (dismissTopmostEscape()) {
          keyEvent.preventDefault();
        }
      });
    } else if (escapeEntries.size === 0 && removeKeydownListener) {
      removeKeydownListener();
      removeKeydownListener = null;
    }
  };

  return {
    setHostNode(name, node) {
      const prev = hosts.get(name) ?? null;
      if (prev === node) {
        return;
      }
      if (node) {
        hosts.set(name, node);
      } else {
        hosts.delete(name);
      }
      const listeners = hostListeners.get(name);
      if (!listeners) {
        return;
      }
      for (const listener of [...listeners]) {
        listener();
      }
    },

    subscribeHost(name, listener) {
      let listeners = hostListeners.get(name);
      if (!listeners) {
        listeners = new Set();
        hostListeners.set(name, listeners);
      }
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
        if (listeners.size === 0) {
          hostListeners.delete(name);
        }
      };
    },

    getHostNode(name) {
      return hosts.get(name) ?? null;
    },

    registerEscape(id, onDismiss) {
      escapeEntries.set(id, onDismiss);
      syncEscapeListener();
    },

    unregisterEscape(id) {
      if (escapeEntries.delete(id)) {
        syncEscapeListener();
      }
    },

    dismissTopmostEscape,
  };
}

let defaultPortalStore: PortalStore | null = null;
function getDefaultPortalStore(): PortalStore {
  if (!defaultPortalStore) {
    defaultPortalStore = createPortalStore({ autoEscapeListener: true });
  }
  return defaultPortalStore;
}

const PortalContext = createContext<PortalStore | null>(null);

export interface PortalProviderProps {
  children?: ReactNode;
}

/**
 * Optional provider that isolates portal host registration and LIFO Escape handling
 * to a React subtree. Portals work without it by falling back to the root node and
 * a shared demand-driven LIFO Escape stack.
 */
export function PortalProvider({ children }: PortalProviderProps) {
  const [store] = useState(() => createPortalStore());

  useEffect(() => {
    return addEventListener('keydown', (event: unknown) => {
      const keyEvent = event as KeyboardEvent;
      if (!keyEvent || keyEvent.defaultPrevented || keyEvent.key !== 'Escape') {
        return;
      }
      if (store.dismissTopmostEscape()) {
        keyEvent.preventDefault();
      }
    });
  }, [store]);

  return <PortalContext.Provider value={store}>{children}</PortalContext.Provider>;
}

function PortalDismissScrim({ label, onDismiss }: { label?: string; onDismiss: () => void }) {
  const stage = useStageSize();
  const width = Math.max(0, Math.round(stage.width));
  const height = Math.max(0, Math.round(stage.height));

  return (
    <clip
      x={0}
      y={0}
      width={width}
      height={height}
      interactive
      label={label ? `${label}:dismiss` : 'portal:dismiss'}
      onClick={(event) => {
        event.stopPropagation();
        onDismiss();
      }}
    />
  );
}

export interface PortalHostProps {
  name?: string;
  zIndex?: number;
  label?: string;
}

/**
 * Optional named top-level Moyu `Node` container for `<Portal host={name}>`.
 * Never re-renders when portal contents mount, update, or unmount.
 */
export function PortalHost({ name = DEFAULT_HOST, zIndex = DEFAULT_Z_INDEX, label }: PortalHostProps) {
  const store = useContext(PortalContext);
  if (!store) {
    throw new Error('<PortalHost> must be rendered inside a <PortalProvider>.');
  }

  const handleRef = useCallback(
    (node: Node | null) => {
      store.setHostNode(name, node);
    },
    [store, name],
  );

  return <container ref={handleRef} zIndex={zIndex} hitTestSelf={false} label={label ?? `portal-host:${name}`} />;
}

export interface PortalProps {
  host?: string;
  /** Explicit target `Node` container; overrides `host` lookup when provided. */
  container?: Node;
  zIndex?: number;
  interactive?: boolean;
  dismissOnOutsideClick?: boolean;
  dismissOnEscape?: boolean;
  onDismiss?: () => void;
  label?: string;
  children?: ReactNode;
}

/**
 * Renders `children` into the matching `<PortalHost>`, explicit `container`, or
 * root node using Moyu's native reconciler `createPortal`.
 */
export function Portal({
  host = DEFAULT_HOST,
  container,
  zIndex,
  interactive,
  dismissOnOutsideClick,
  dismissOnEscape,
  onDismiss,
  label,
  children,
}: PortalProps) {
  const contextStore = useContext(PortalContext);
  const store = contextStore ?? getDefaultPortalStore();
  const id = useId();
  const onDismissRef = useRef(onDismiss);
  onDismissRef.current = onDismiss;

  const hostNode = useSyncExternalStore(
    (onStoreChange) => (contextStore && !container ? contextStore.subscribeHost(host, onStoreChange) : () => {}),
    () => (contextStore && !container ? contextStore.getHostNode(host) : null),
  );

  const [allowRootFallback, setAllowRootFallback] = useState(false);

  // Wait one commit for sibling `<PortalHost>` refs before falling back to the root node.
  useLayoutEffect(() => {
    const hasHost = Boolean(hostNode ?? contextStore?.getHostNode(host));
    setAllowRootFallback(Boolean(contextStore && !container && !hasHost));
  }, [contextStore, container, host, hostNode]);

  const escapeActive = Boolean(dismissOnEscape && onDismiss);

  useLayoutEffect(() => {
    if (!escapeActive) {
      return;
    }
    store.registerEscape(id, () => {
      onDismissRef.current?.();
    });
    return () => {
      store.unregisterEscape(id);
    };
  }, [store, id, escapeActive]);

  let targetNode: Node | null;
  let effectiveZIndex = zIndex;
  if (container) {
    targetNode = container;
  } else if (hostNode) {
    targetNode = hostNode;
  } else if (!contextStore || allowRootFallback) {
    targetNode = Node.rootNode();
    effectiveZIndex = zIndex ?? DEFAULT_Z_INDEX;
  } else {
    targetNode = null;
  }

  if (!targetNode) {
    return null;
  }

  return createPortal(
    <container zIndex={effectiveZIndex} interactive={interactive} hitTestSelf={false} label={label ?? 'portal-entry'}>
      {/* Scrim precedes children so reverse paint-order hit testing lets portal content win. */}
      {dismissOnOutsideClick && onDismiss ? <PortalDismissScrim label={label} onDismiss={onDismiss} /> : null}
      {children}
    </container>,
    targetNode,
    id,
  );
}
