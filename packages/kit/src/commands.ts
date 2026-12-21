import type { AudioCommand } from './bindings/AudioCommand';
import type { EditableCommand } from './bindings/EditableCommand';
import type { InputCommand } from './bindings/InputCommand';
import type { GamepadCommand } from './bindings/GamepadCommand';
import type { Live2dCommand } from './bindings/Live2dCommand';
import type { ScenarioCommand } from './bindings/ScenarioCommand';
import type { ShaderCommand } from './bindings/ShaderCommand';
import type { SpineCommand } from './bindings/SpineCommand';
import type { SteamCommand } from './bindings/SteamCommand';
import type { SystemCommand } from './bindings/SystemCommand';
import type { TextCommand } from './bindings/TextCommand';
import type { VideoCommand } from './bindings/VideoCommand';
import type { MakeNullOptional } from './utils';

type _Command =
  | AudioCommand
  | EditableCommand
  | InputCommand
  | TextCommand
  | GamepadCommand
  | Live2dCommand
  | ScenarioCommand
  | ShaderCommand
  | SpineCommand
  | SteamCommand
  | SystemCommand
  | VideoCommand;

export type Command = MakeNullOptional<_Command>;

export type MaybePromise = any;

export * from './bindings/AudioCommand';
export * from './bindings/EditableChangeSource';
export * from './bindings/EditableCommand';
export * from './bindings/EditableEvent';
export * from './bindings/EditableState';
export * from './bindings/InputChangeSource';
export * from './bindings/InputCommand';
export * from './bindings/InputEvent';
export * from './bindings/InputSelection';
export * from './bindings/InputState';
export * from './bindings/InputVerticalAlign';
export * from './bindings/GamepadCommand';
export * from './bindings/Live2dCommand';
export * from './bindings/Live2dEvent';
export * from './bindings/Live2dMetadata';
export * from './bindings/SpineCommand';
export * from './bindings/SpineEvent';
export * from './bindings/SpineMetadata';
export * from './bindings/EntryIdentity';
export * from './bindings/ScenarioCommand';
export * from './bindings/SystemCommand';
export * from './bindings/TextCommand';
export * from './bindings/VideoCommand';
export * from './bindings/RetainMode';
export * from './bindings/AudioSettings';
export * from './bindings/EffectParams';
export * from './bindings/ShaderBuiltin';
export * from './bindings/ShaderBuiltinName';
export * from './bindings/ShaderCommand';
export * from './bindings/ShaderParam';
export * from './bindings/ShaderParamType';
export * from './bindings/ShaderSource';
export * from './bindings/ShaderTimeControl';
export * from './bindings/DlcProgress';
export * from './bindings/OverlayDialog';
export * from './bindings/OverlayNotificationPosition';
export * from './bindings/OverlayStoreFlag';
export * from './bindings/PlatformInfo';
export * from './bindings/SteamCommand';
export * from './bindings/TimelinePossibleClip';
export * from './bindings/WindowState';
