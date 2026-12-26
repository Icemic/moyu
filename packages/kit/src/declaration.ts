/* eslint-disable @typescript-eslint/no-empty-object-type */
import type { ClassAttributes, ReactNode } from 'react';
import type { Node } from './node';
import type { BubbleEvent } from './events/base';
import type { MouseEvent } from './events/mouse';
import type { TouchEvent } from './events/touch';
import type { KeyboardEvent } from './events/keyboard';
import type { WheelEvent } from './events/wheel';
import type { LayoutEvent } from './bindings/LayoutEvent';
import type { NodeProps } from './bindings/NodeProps';
import type { VBoxProps } from './bindings/VBoxProps';
import type { HBoxProps } from './bindings/HBoxProps';
import type { BorderRadius } from './bindings/BorderRadius';
import type { BorderWidth } from './bindings/BorderWidth';
import type { ClipProps } from './bindings/ClipProps';
import type { EditableEvent } from './bindings/EditableEvent';
import type { EditableProps } from './bindings/EditableProps';
import type { GradientStop } from './bindings/GradientStop';
import type { InputEvent } from './bindings/InputEvent';
import type { InputProps } from './bindings/InputProps';
import type { FilterProps } from './bindings/FilterProps';
import type { BackdropProps } from './bindings/BackdropProps';
import type { RectGradient } from './bindings/RectGradient';
import type { RectProps } from './bindings/RectProps';
import type { RectShadow } from './bindings/RectShadow';
import type { SpriteProps } from './bindings/SpriteProps';

export type { BorderRadius, BorderWidth, GradientStop, RectGradient, RectProps, RectShadow };
import type { TextProps } from './bindings/TextProps';
import type { TextInteractionEvent } from './bindings/TextInteractionEvent';
import type { TextLayoutEvent } from './bindings/TextLayoutEvent';
import type { ShaderProps } from './bindings/ShaderProps';
import type { ShaderSlotProps } from './bindings/ShaderSlotProps';
import type { AnimationProps } from './bindings/AnimationProps';
import type { VideoProps } from './bindings/VideoProps';
import type { Live2dEvent } from './bindings/Live2dEvent';
import type { Live2dProps } from './bindings/Live2dProps';
import type { SpineEvent } from './bindings/SpineEvent';
import type { SpineProps } from './bindings/SpineProps';

export type Tuple2 = [number, number];
export type Tuple3 = [number, number, number];
export type Tuple4 = [number, number, number, number];

export type DetailedMoyuProps<E extends MoyuNodeAttributes> = ClassAttributes<Node> & E;

// interface DOMElement<P extends HTMLAttributes<T> | SVGAttributes<T>, T extends Element>
//   extends ReactElement<P, string> {
//   ref: LegacyRef<T>;
// }

export type MoyuEventHandler<T extends BubbleEvent> = (event: T) => void;

export interface MoyuListenerAttributes {
  onClick?: MoyuEventHandler<MouseEvent>;
  onMouseEnter?: MoyuEventHandler<MouseEvent>;
  onMouseLeave?: MoyuEventHandler<MouseEvent>;
  onMouseDown?: MoyuEventHandler<MouseEvent>;
  onMouseUp?: MoyuEventHandler<MouseEvent>;
  onMouseMove?: MoyuEventHandler<MouseEvent>;
  onAuxClick?: MoyuEventHandler<MouseEvent>;
  onDoubleClick?: MoyuEventHandler<MouseEvent>;
  onContextMenu?: MoyuEventHandler<MouseEvent>;
  onKeyDown?: MoyuEventHandler<KeyboardEvent>;
  onKeyUp?: MoyuEventHandler<KeyboardEvent>;
  onKeyPress?: MoyuEventHandler<KeyboardEvent>;
  onWheel?: MoyuEventHandler<WheelEvent>;
  onTouchStart?: MoyuEventHandler<TouchEvent>;
  onTouchMove?: MoyuEventHandler<TouchEvent>;
  onTouchEnd?: MoyuEventHandler<TouchEvent>;
  onTouchCancel?: MoyuEventHandler<TouchEvent>;
}

export type MoyuNodeAttributes = MoyuListenerAttributes &
  NodeProps & {
    children?: ReactNode;
  };

export type MoyuContainerAttributes = MoyuNodeAttributes;
export type MoyuVBoxAttributes = VBoxProps & MoyuNodeAttributes & { onLayout?: (event: LayoutEvent) => void };
export type MoyuHBoxAttributes = HBoxProps & MoyuNodeAttributes & { onLayout?: (event: LayoutEvent) => void };
export type MoyuClipAttributes = ClipProps & MoyuNodeAttributes;
export type MoyuEditableAttributes = EditableProps &
  MoyuNodeAttributes & {
    onFocus?: (event: Extract<EditableEvent, { type: 'focus' }>) => void;
    onBlur?: (event: Extract<EditableEvent, { type: 'blur' }>) => void;
    onInput?: (event: Extract<EditableEvent, { type: 'input' }>) => void;
    onChange?: (event: Extract<EditableEvent, { type: 'change' }>) => void;
    onCompositionStart?: (event: Extract<EditableEvent, { type: 'compositionStart' }>) => void;
    onCompositionUpdate?: (event: Extract<EditableEvent, { type: 'compositionUpdate' }>) => void;
    onCompositionEnd?: (event: Extract<EditableEvent, { type: 'compositionEnd' }>) => void;
  };
export type MoyuInputAttributes = InputProps &
  MoyuNodeAttributes & {
    onFocus?: (event: Extract<InputEvent, { type: 'focus' }>) => void;
    onBlur?: (event: Extract<InputEvent, { type: 'blur' }>) => void;
    onInput?: (event: Extract<InputEvent, { type: 'input' }>) => void;
    onChange?: (event: Extract<InputEvent, { type: 'change' }>) => void;
    onSelectionChange?: (event: Extract<InputEvent, { type: 'selectionChange' }>) => void;
    onCompositionStart?: (event: Extract<InputEvent, { type: 'compositionStart' }>) => void;
    onCompositionUpdate?: (event: Extract<InputEvent, { type: 'compositionUpdate' }>) => void;
    onCompositionEnd?: (event: Extract<InputEvent, { type: 'compositionEnd' }>) => void;
  };
export type MoyuFilterAttributes = FilterProps & MoyuNodeAttributes;
export type MoyuBackdropAttributes = BackdropProps & MoyuNodeAttributes;
export type MoyuAnimationAttributes = AnimationProps & MoyuNodeAttributes;
export type MoyuShaderAttributes = ShaderProps &
  MoyuNodeAttributes & {
    onPrepared?: () => void;
    onFinished?: () => void;
  };
export type MoyuShaderSlotAttributes = ShaderSlotProps & MoyuNodeAttributes;
export type MoyuVideoAttributes = VideoProps &
  MoyuNodeAttributes & {
    onEnded?: () => void;
    onStateChange?: (state: string) => void;
  };
export type MoyuLive2dAttributes = Live2dProps &
  MoyuNodeAttributes & {
    /** The model finished loading; the payload holds its full metadata. */
    onReady?: (event: Extract<Live2dEvent, { type: 'ready' }>) => void;
    onMotionFinished?: (event: Extract<Live2dEvent, { type: 'motionFinished' }>) => void;
    onMotionEvent?: (event: Extract<Live2dEvent, { type: 'motionEvent' }>) => void;
    onBlendModeUnsupported?: (event: Extract<Live2dEvent, { type: 'blendModeUnsupported' }>) => void;
    /**
     * A press landed on a hit area, reported per area when several overlap.
     * Requires the `hitTest` prop.
     */
    onHit?: (event: Extract<Live2dEvent, { type: 'hit' }>) => void;
    onError?: (event: Extract<Live2dEvent, { type: 'error' }>) => void;
  };
export type MoyuSpineAttributes = SpineProps &
  MoyuNodeAttributes & {
    /** The model finished parsing; the payload holds its full metadata. */
    onReady?: (event: Extract<SpineEvent, { type: 'ready' }>) => void;
    onTrackStart?: (event: Extract<SpineEvent, { type: 'trackStart' }>) => void;
    onTrackComplete?: (event: Extract<SpineEvent, { type: 'trackComplete' }>) => void;
    onTrackEnd?: (event: Extract<SpineEvent, { type: 'trackEnd' }>) => void;
    /**
     * The terminal signal for a playback: it fires for completion,
     * interruption and cancellation alike, so waiting on it always returns.
     */
    onTrackDispose?: (event: Extract<SpineEvent, { type: 'trackDispose' }>) => void;
    onTrackEvent?: (event: Extract<SpineEvent, { type: 'trackEvent' }>) => void;
    /** A press landed inside a named bounding box; requires the `hitArea` prop. */
    onHit?: (event: Extract<SpineEvent, { type: 'hit' }>) => void;
    onError?: (event: Extract<SpineEvent, { type: 'error' }>) => void;
  };
export type MoyuRectAttributes = RectProps & MoyuNodeAttributes;
export type MoyuSpriteAttributes = SpriteProps & MoyuNodeAttributes;
export type MoyuTextAttributes = TextProps &
  MoyuNodeAttributes & {
    onStart?: () => void;
    onFinish?: () => void;
    onProgress?: (progress: number) => void;
    onTextLayout?: (event: TextLayoutEvent) => void;
    onInteraction?: (event: TextInteractionEvent) => void;
  };

// eslint-disable-next-line @typescript-eslint/no-namespace
export declare namespace JSX {
  type ElementType = string | React.JSXElementConstructor<any>;
  interface Element extends React.ReactElement<any, any> {}
  interface ElementClass extends React.Component<any> {
    render(): React.ReactNode;
  }
  interface ElementAttributesProperty {
    props: {};
  }
  interface ElementChildrenAttribute {
    children: {};
  }

  interface IntrinsicAttributes extends React.Attributes {}
  interface IntrinsicClassAttributes<T> extends React.ClassAttributes<T> {}

  interface IntrinsicElements {
    container: DetailedMoyuProps<MoyuContainerAttributes>;
    vbox: DetailedMoyuProps<MoyuVBoxAttributes>;
    hbox: DetailedMoyuProps<MoyuHBoxAttributes>;
    rect: DetailedMoyuProps<MoyuRectAttributes>;
    sprite: DetailedMoyuProps<MoyuSpriteAttributes>;
    text: DetailedMoyuProps<MoyuTextAttributes>;
    clip: DetailedMoyuProps<MoyuClipAttributes>;
    editable: DetailedMoyuProps<MoyuEditableAttributes>;
    input: DetailedMoyuProps<MoyuInputAttributes>;
    filter: DetailedMoyuProps<MoyuFilterAttributes>;
    backdrop: DetailedMoyuProps<MoyuBackdropAttributes>;
    animation: DetailedMoyuProps<MoyuAnimationAttributes>;
    shader: DetailedMoyuProps<MoyuShaderAttributes>;
    'shader-slot': DetailedMoyuProps<MoyuShaderSlotAttributes>;
    video: DetailedMoyuProps<MoyuVideoAttributes>;
    live2d: DetailedMoyuProps<MoyuLive2dAttributes>;
    spine: DetailedMoyuProps<MoyuSpineAttributes>;
  }
}
