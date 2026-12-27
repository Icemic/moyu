import { useEffect, useRef } from 'react';
import type { WindowState } from '../bindings/WindowState';
import type { MoyuClipAttributes } from '../declaration';
import { addEventListener } from '../events';
import { MouseButton, type MouseEvent } from '../events/mouse';
import { getWindowState, setWindowState, startDragWindow } from '../system';

export interface WindowDragRegionProps extends Omit<MoyuClipAttributes, 'width' | 'height'> {
  width: number;
  height: number;
  doubleClickMaximize?: boolean;
  onWindowStateChange?: (state: WindowState) => void;
}

const DOUBLE_CLICK_MS = 400;
const DOUBLE_CLICK_SLOP_PX = 6;
const DRAG_THRESHOLD_PX = 4;

/**
 * Asset-free frameless window drag region backed by `<clip>`.
 *
 * Defers `startDragWindow()` until the pointer moves past a small threshold so a second click
 * is never swallowed by the OS modal move loop before double-click maximize can fire.
 */
export function WindowDragRegion({
  width,
  height,
  doubleClickMaximize = true,
  onWindowStateChange,
  interactive = true,
  onMouseDown,
  onMouseMove,
  onMouseUp,
  onMouseLeave,
  onDoubleClick,
  children,
  ...clipProps
}: WindowDragRegionProps) {
  const lastDownRef = useRef<{ time: number; x: number; y: number } | null>(null);
  const pendingDragRef = useRef<{ x: number; y: number } | null>(null);

  useEffect(() => {
    return addEventListener('mouseup', () => {
      pendingDragRef.current = null;
    });
  }, []);

  const toggleMaximize = () => {
    void getWindowState()
      .then(async (state) => {
        const next: WindowState = state === 'maximized' ? 'idle' : 'maximized';
        await setWindowState(next);
        onWindowStateChange?.(next);
      })
      .catch(() => {});
  };

  const handleMouseDown = (event: MouseEvent) => {
    onMouseDown?.(event);
    if (event.defaultPrevented || event.synthetic || event.button !== MouseButton.Left) {
      return;
    }

    const now = Date.now();
    const prev = lastDownRef.current;
    if (
      doubleClickMaximize &&
      prev &&
      now - prev.time <= DOUBLE_CLICK_MS &&
      Math.hypot(event.clientX - prev.x, event.clientY - prev.y) <= DOUBLE_CLICK_SLOP_PX
    ) {
      lastDownRef.current = null;
      pendingDragRef.current = null;
      toggleMaximize();
      return;
    }

    lastDownRef.current = { time: now, x: event.clientX, y: event.clientY };
    pendingDragRef.current = { x: event.clientX, y: event.clientY };
  };

  const handleMouseMove = (event: MouseEvent) => {
    onMouseMove?.(event);
    if (event.defaultPrevented) {
      pendingDragRef.current = null;
      return;
    }
    const pending = pendingDragRef.current;
    if (!pending) {
      return;
    }
    if (Math.hypot(event.clientX - pending.x, event.clientY - pending.y) >= DRAG_THRESHOLD_PX) {
      pendingDragRef.current = null;
      lastDownRef.current = null;
      void startDragWindow().catch(() => {});
    }
  };

  const handleMouseUp = (event: MouseEvent) => {
    onMouseUp?.(event);
    pendingDragRef.current = null;
  };

  const handleMouseLeave = (event: MouseEvent) => {
    onMouseLeave?.(event);
    pendingDragRef.current = null;
  };

  const handleDoubleClick = (event: MouseEvent) => {
    onDoubleClick?.(event);
    // Double-click maximize is handled directly inside `handleMouseDown` above; keep this
    // hook purely for consumer listeners so we never double-toggle.
  };

  // ClipProps deserializes width/height as u32 in Rust and panics on invalid types.
  const clipWidth = Math.max(0, Math.round(width));
  const clipHeight = Math.max(0, Math.round(height));

  return (
    <clip
      {...clipProps}
      width={clipWidth}
      height={clipHeight}
      interactive={interactive}
      onMouseDown={handleMouseDown}
      onMouseMove={handleMouseMove}
      onMouseUp={handleMouseUp}
      onMouseLeave={handleMouseLeave}
      onDoubleClick={handleDoubleClick}
    >
      {children}
    </clip>
  );
}
