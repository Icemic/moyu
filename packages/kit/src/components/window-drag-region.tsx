import type { WindowState } from '../bindings/WindowState';
import type { MoyuClipAttributes } from '../declaration';
import { MouseButton, type MouseEvent } from '../events/mouse';
import { getWindowState, setWindowState, startDragWindow } from '../system';

export interface WindowDragRegionProps extends Omit<MoyuClipAttributes, 'width' | 'height'> {
  width: number;
  height: number;
  doubleClickMaximize?: boolean;
  onWindowStateChange?: (state: WindowState) => void;
}

/**
 * Asset-free frameless window drag region backed by `<clip>`.
 */
export function WindowDragRegion({
  width,
  height,
  doubleClickMaximize = true,
  onWindowStateChange,
  interactive = true,
  onMouseDown,
  onDoubleClick,
  children,
  ...clipProps
}: WindowDragRegionProps) {
  const handleMouseDown = (event: MouseEvent) => {
    onMouseDown?.(event);
    if (event.defaultPrevented || event.synthetic || event.button !== MouseButton.Left) {
      return;
    }
    void startDragWindow().catch(() => {});
  };

  const handleDoubleClick = (event: MouseEvent) => {
    onDoubleClick?.(event);
    if (event.defaultPrevented || !doubleClickMaximize || event.button !== MouseButton.Left) {
      return;
    }
    void getWindowState()
      .then(async (state) => {
        const next: WindowState = state === 'maximized' ? 'idle' : 'maximized';
        await setWindowState(next);
        onWindowStateChange?.(next);
      })
      .catch(() => {});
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
      onDoubleClick={handleDoubleClick}
    >
      {children}
    </clip>
  );
}
