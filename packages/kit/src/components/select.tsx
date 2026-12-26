import { useRef, useState } from 'react';
import type { SpriteProps } from '../bindings/SpriteProps';
import type { MoyuNodeAttributes } from '../declaration';
import { useStageSize } from '../hooks/useStageSize';
import type { NodeBounds } from '../moyu';
import type { Node } from '../node';
import { Button, type PressEvent } from './button';
import type { ControlSpriteProps, ControlStateValue, ControlTextStyle } from './control';
import { Portal, clampToStage } from './portal';

export interface SelectOption {
  text: string;
  value: string;
}

export interface SelectListProps extends Omit<SpriteProps, 'src' | 'targetHeight'> {
  src: string;
  paddingX?: number;
  paddingY?: number;
  gap?: number;
  offsetX?: number;
  offsetY?: number;
}

export interface SelectOptionSpriteProps extends Omit<ControlSpriteProps, 'targetHeight'> {
  targetHeight: number;
}

export interface SelectProps extends Omit<MoyuNodeAttributes, 'onClick'> {
  value?: string;
  defaultValue?: string;
  onValueChange?: (value: string, option: SelectOption) => void;
  onPress?: (event: PressEvent) => void;
  disabled?: boolean;
  options: readonly SelectOption[];
  trigger: ControlSpriteProps;
  list: SelectListProps;
  option: SelectOptionSpriteProps;
  textStyle?: ControlStateValue<ControlTextStyle>;
  textOffsetX?: number;
  textOffsetY?: number;
  textAlign?: 'left' | 'center' | 'right';
  /** Render the dropdown list in a top-level `<Portal>` (default `true`). */
  portal?: boolean;
  /** Target `<PortalHost>` name when rendering via portal. */
  portalHost?: string;
  /** Override the portal layer `zIndex`. */
  portalZIndex?: number;
}

export function Select({
  value,
  defaultValue,
  onValueChange,
  onPress,
  disabled = false,
  options,
  trigger,
  list,
  option,
  textStyle,
  textOffsetX,
  textOffsetY,
  textAlign,
  portal = true,
  portalHost,
  portalZIndex,
  anchor,
  pivot = anchor,
  ...containerProps
}: SelectProps) {
  const containerRef = useRef<Node>(null);
  const [internalValue, setInternalValue] = useState(defaultValue);
  const [open, setOpen] = useState(false);
  const [anchorBounds, setAnchorBounds] = useState<NodeBounds | null>(null);
  const stage = useStageSize();

  const currentValue = value ?? internalValue;
  const currentOption = options.find((item) => item.value === currentValue);
  const { paddingX = 0, paddingY = 0, gap = 0, offsetX = 0, offsetY = 0, ...listSprite } = list;
  const listHeight = paddingY * 2 + options.length * option.targetHeight + Math.max(0, options.length - 1) * gap;

  const optionList = (
    <vbox x={paddingX} y={paddingY} gap={gap}>
      {options.map((item) => (
        <Button
          key={item.value}
          sprite={option}
          lockOn={item.value === currentValue ? 'press' : undefined}
          text={item.text}
          textStyle={textStyle}
          textOffsetX={textOffsetX}
          textOffsetY={textOffsetY}
          textAlign={textAlign}
          onPress={(event) => {
            if (event.defaultPrevented) {
              return;
            }
            if (value === undefined) {
              setInternalValue(item.value);
            }
            onValueChange?.(item.value, item);
            setOpen(false);
          }}
        />
      ))}
    </vbox>
  );

  const renderDropdown = () => {
    if (!open || disabled) {
      return undefined;
    }

    if (!portal) {
      return (
        <sprite
          {...listSprite}
          excludeFromLayout
          targetHeight={listHeight}
          x={offsetX}
          y={(trigger.targetHeight ?? 0) + offsetY}
        >
          {optionList}
        </sprite>
      );
    }

    const fallbackBounds: NodeBounds = {
      x: 0,
      y: 0,
      width: trigger.targetWidth ?? 0,
      height: trigger.targetHeight ?? 0,
    };
    const resolvedAnchor = anchorBounds ?? fallbackBounds;
    const menuWidth = list.targetWidth ?? (resolvedAnchor.width || option.targetWidth || 0);
    const belowY = resolvedAnchor.y + resolvedAnchor.height + offsetY;
    const fitsBelow = belowY + listHeight <= stage.height - 8;
    const rawY = fitsBelow ? belowY : resolvedAnchor.y - listHeight - offsetY;
    const pos = clampToStage({
      x: resolvedAnchor.x + offsetX,
      y: rawY,
      width: menuWidth,
      height: listHeight,
      stageWidth: stage.width,
      stageHeight: stage.height,
      margin: 8,
    });

    return (
      <Portal
        host={portalHost}
        zIndex={portalZIndex}
        dismissOnOutsideClick
        dismissOnEscape
        onDismiss={() => setOpen(false)}
        label={containerProps.label ? `${containerProps.label}:list` : 'select:list'}
      >
        <sprite {...listSprite} targetHeight={listHeight} x={pos.x} y={pos.y}>
          {optionList}
        </sprite>
      </Portal>
    );
  };

  return (
    <container
      {...containerProps}
      ref={containerRef}
      anchor={anchor}
      pivot={pivot}
      interactive={disabled ? false : containerProps.interactive}
      hitTestSelf={false}
    >
      <Button
        sprite={trigger}
        disabled={disabled}
        lockOn={open ? 'press' : undefined}
        text={currentOption?.text ?? ''}
        textStyle={textStyle}
        textOffsetX={textOffsetX}
        textOffsetY={textOffsetY}
        textAlign={textAlign}
        onPress={(event) => {
          onPress?.(event);
          if (event.defaultPrevented) {
            return;
          }
          if (!open && portal) {
            const measured = containerRef.current?.getBounds();
            if (measured && (measured.width > 0 || measured.height > 0)) {
              setAnchorBounds(measured);
            } else {
              setAnchorBounds({
                x: event.clientX - event.offsetX,
                y: event.clientY - event.offsetY,
                width: trigger.targetWidth ?? 0,
                height: trigger.targetHeight ?? 0,
              });
            }
          }
          setOpen((active) => !active);
        }}
      />
      {renderDropdown()}
    </container>
  );
}
