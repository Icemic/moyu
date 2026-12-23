import { forwardRef, useCallback, useEffect, useImperativeHandle, useRef, useState } from 'react';
import type { InputEvent } from '../bindings/InputEvent';
import type { InputState } from '../bindings/InputState';
import type { InputVerticalAlign } from '../bindings/InputVerticalAlign';
import type { MoyuNodeAttributes, MoyuSpriteAttributes, MoyuTextAttributes } from '../declaration';
import { addEventListener } from '../events';
import { blurEditable, focusEditable } from '../moyu';
import type { Node } from '../node';
import { mergeEvent } from '../utils';

export interface InputCaretStyle {
  color?: string;
  width?: number;
  blinkInterval?: number;
}

export interface InputBackgroundStyle
  extends Omit<MoyuSpriteAttributes, 'children' | 'interactive' | 'targetWidth' | 'targetHeight'> {}

export interface InputBackgroundStates {
  idle: InputBackgroundStyle;
  hover?: InputBackgroundStyle;
  press?: InputBackgroundStyle;
  focused?: InputBackgroundStyle;
  readOnly?: InputBackgroundStyle;
  disabled?: InputBackgroundStyle;
}

export type InputBackground = InputBackgroundStyle | InputBackgroundStates;

export type InputTextStyle = Pick<
  MoyuTextAttributes,
  | 'align'
  | 'blockIndent'
  | 'indent'
  | 'firstLineIndentPolicy'
  | 'whiteSpace'
  | 'textWrap'
  | 'tabSize'
  | 'writingMode'
  | 'lineLengthGrid'
  | 'rubyLineHeightMode'
  | 'inlineObjectMinimumClearance'
  | 'emphasisDotGap'
  | 'fontSize'
  | 'fontFamilies'
  | 'fontWeight'
  | 'italic'
  | 'fontSynthesis'
  | 'baselineShift'
  | 'inlineAttachment'
  | 'locale'
  | 'fillColor'
  | 'lineHeight'
  | 'stroke'
  | 'shadow'
  | 'strokeColor'
  | 'strokeWidth'
  | 'shadowColor'
  | 'shadowOffsetX'
  | 'shadowOffsetY'
  | 'shadowBlur'
  | 'shadowWidth'
>;

export interface InputProps
  extends Omit<MoyuNodeAttributes, 'children' | 'onFocus' | 'onBlur' | 'onInput' | 'onChange' | 'onSelectionChange'> {
  value?: string;
  defaultValue?: string;
  placeholder?: string;
  placeholderColor?: string;
  disabled?: boolean;
  readOnly?: boolean;
  autoFocus?: boolean;
  secureTextEntry?: boolean;
  width: number;
  height: number;
  paddingX?: number;
  paddingY?: number;
  verticalAlign?: InputVerticalAlign;
  textStyle: InputTextStyle;
  caret?: InputCaretStyle;
  selectionColor?: string;
  background?: InputBackground;
  onInput?: (state: InputState) => void;
  onChange?: (state: InputState, source: Extract<InputEvent, { type: 'change' }>['source']) => void;
  onSelectionChange?: (state: InputState) => void;
  onFocus?: (state: InputState) => void;
  onBlur?: (state: InputState) => void;
  onCompositionStart?: (state: InputState) => void;
  onCompositionUpdate?: (state: InputState) => void;
  onCompositionEnd?: (state: InputState) => void;
}

export interface InputHandle {
  focus(): void;
  blur(): void;
  getState(): InputState;
  setSelection(anchor: number, focus: number): void;
  selectAll(): void;
  copy(): void;
  cut(): void;
  paste(): void;
  undo(): void;
  redo(): void;
  clearHistory(): void;
}

interface TextInputBaseProps extends InputProps {
  multiline: boolean;
  defaultVerticalAlign: InputVerticalAlign;
}

export const TextInputBase = forwardRef<InputHandle, TextInputBaseProps>(function TextInputBase(
  {
    value,
    defaultValue = '',
    placeholder = '',
    placeholderColor,
    disabled = false,
    readOnly = false,
    autoFocus = false,
    secureTextEntry = false,
    width,
    height,
    paddingX = 0,
    paddingY = 0,
    verticalAlign,
    textStyle,
    caret,
    selectionColor,
    background,
    multiline,
    defaultVerticalAlign,
    onInput,
    onChange,
    onSelectionChange,
    onFocus,
    onBlur,
    onCompositionStart,
    onCompositionUpdate,
    onCompositionEnd,
    interactive,
    cursor = 'text',
    onMouseEnter,
    onMouseLeave,
    onMouseDown,
    onMouseUp,
    onTouchStart,
    onTouchEnd,
    onTouchCancel,
    ...nodeProps
  },
  ref,
) {
  const inputRef = useRef<Node>(null);
  const initialValueRef = useRef(value ?? defaultValue);
  const initialValue = initialValueRef.current;
  const stateRef = useRef<InputState>({
    value: initialValue,
    isComposing: false,
    compositionText: '',
    selection: { anchor: initialValue.length, focus: initialValue.length },
    canUndo: false,
    canRedo: false,
  });
  const [focused, setFocused] = useState(false);
  const [hovered, setHovered] = useState(false);
  const [pressed, setPressed] = useState(false);
  const shouldAutoFocusRef = useRef(autoFocus && !disabled);
  const viewportWidth = Math.max(0, Math.round(width));
  const viewportHeight = Math.max(0, Math.round(height));
  const backgroundStyle =
    background && 'idle' in background
      ? disabled
        ? (background.disabled ?? background.idle)
        : readOnly
          ? (background.readOnly ?? background.idle)
          : pressed
            ? (background.press ?? background.idle)
            : focused
              ? (background.focused ?? background.idle)
              : hovered
                ? (background.hover ?? background.idle)
                : background.idle
      : background;

  const updateState = useCallback((nextState: InputState) => {
    const previous = stateRef.current;
    if (
      previous.value === nextState.value &&
      previous.isComposing === nextState.isComposing &&
      previous.compositionText === nextState.compositionText &&
      previous.selection.anchor === nextState.selection.anchor &&
      previous.selection.focus === nextState.selection.focus &&
      previous.canUndo === nextState.canUndo &&
      previous.canRedo === nextState.canRedo
    ) {
      return;
    }
    stateRef.current = nextState;
  }, []);

  const handleInput = useCallback(
    (event: Extract<InputEvent, { type: 'input' }>) => {
      updateState(event.state);
      onInput?.(event.state);
    },
    [onInput, updateState],
  );

  const handleChange = useCallback(
    (event: Extract<InputEvent, { type: 'change' }>) => {
      updateState(event.state);
      onChange?.(event.state, event.source);
    },
    [onChange, updateState],
  );

  const handleSelectionChange = useCallback(
    (event: Extract<InputEvent, { type: 'selectionChange' }>) => {
      updateState(event.state);
      onSelectionChange?.(event.state);
    },
    [onSelectionChange, updateState],
  );

  const handleFocus = useCallback(
    (event: Extract<InputEvent, { type: 'focus' }>) => {
      updateState(event.state);
      setFocused(true);
      onFocus?.(event.state);
    },
    [onFocus, updateState],
  );

  const handleBlur = useCallback(
    (event: Extract<InputEvent, { type: 'blur' }>) => {
      updateState(event.state);
      setFocused(false);
      onBlur?.(event.state);
    },
    [onBlur, updateState],
  );

  const handleCompositionStart = useCallback(
    (event: Extract<InputEvent, { type: 'compositionStart' }>) => {
      updateState(event.state);
      onCompositionStart?.(event.state);
    },
    [onCompositionStart, updateState],
  );
  const handleCompositionUpdate = useCallback(
    (event: Extract<InputEvent, { type: 'compositionUpdate' }>) => {
      updateState(event.state);
      onCompositionUpdate?.(event.state);
    },
    [onCompositionUpdate, updateState],
  );
  const handleCompositionEnd = useCallback(
    (event: Extract<InputEvent, { type: 'compositionEnd' }>) => {
      updateState(event.state);
      onCompositionEnd?.(event.state);
    },
    [onCompositionEnd, updateState],
  );

  useImperativeHandle(
    ref,
    () => ({
      focus: () => {
        if (inputRef.current) {
          focusEditable(inputRef.current.nodeId);
        }
      },
      blur: () => {
        if (inputRef.current) {
          blurEditable(inputRef.current.nodeId);
        }
      },
      getState: () => stateRef.current,
      setSelection: (anchor: number, focus: number) => {
        inputRef.current?.executeCommand({ subCommand: 'setSelection', anchor, focus });
      },
      selectAll: () => {
        inputRef.current?.executeCommand({ subCommand: 'selectAll' });
      },
      copy: () => {
        inputRef.current?.executeCommand({ subCommand: 'copy' });
      },
      cut: () => {
        inputRef.current?.executeCommand({ subCommand: 'cut' });
      },
      paste: () => {
        inputRef.current?.executeCommand({ subCommand: 'paste' });
      },
      undo: () => {
        inputRef.current?.executeCommand({ subCommand: 'undo' });
      },
      redo: () => {
        inputRef.current?.executeCommand({ subCommand: 'redo' });
      },
      clearHistory: () => {
        inputRef.current?.executeCommand({ subCommand: 'clearHistory' });
      },
    }),
    [],
  );

  useEffect(() => {
    if (value === undefined || value === stateRef.current.value) {
      return;
    }
    const next = inputRef.current?.executeCommand({ subCommand: 'getState' }) as InputState | undefined;
    if (next && typeof next === 'object' && 'value' in next) {
      stateRef.current = next;
    } else {
      stateRef.current = {
        ...stateRef.current,
        value,
        selection: {
          anchor: Math.min(stateRef.current.selection.anchor, value.length),
          focus: Math.min(stateRef.current.selection.focus, value.length),
        },
      };
    }
  }, [value]);

  useEffect(() => {
    if (shouldAutoFocusRef.current && inputRef.current) {
      focusEditable(inputRef.current.nodeId);
    }
  }, []);

  useEffect(() => {
    if (!pressed) {
      return;
    }
    const release = () => setPressed(false);
    const removeMouseUp = addEventListener('mouseup', release);
    const removeTouchEnd = addEventListener('touchend', release);
    const removeTouchCancel = addEventListener('touchcancel', release);
    return () => {
      removeMouseUp();
      removeTouchEnd();
      removeTouchCancel();
    };
  }, [pressed]);

  useEffect(() => {
    if (disabled) {
      setHovered(false);
      setPressed(false);
    }
  }, [disabled]);

  const controlledValue = value !== undefined ? value : initialValue;

  return (
    <container
      {...nodeProps}
      interactive={disabled ? false : interactive}
      cursor={cursor}
      onMouseEnter={mergeEvent(onMouseEnter, () => setHovered(true))}
      onMouseLeave={mergeEvent(onMouseLeave, () => {
        setHovered(false);
        setPressed(false);
      })}
      onMouseDown={mergeEvent(onMouseDown, () => setPressed(true))}
      onMouseUp={mergeEvent(onMouseUp, () => {
        setPressed(false);
        setHovered(true);
      })}
      onTouchStart={mergeEvent(onTouchStart, () => setPressed(true))}
      onTouchEnd={mergeEvent(onTouchEnd, () => {
        setPressed(false);
        setHovered(true);
      })}
      onTouchCancel={mergeEvent(onTouchCancel, () => {
        setHovered(false);
        setPressed(false);
      })}
    >
      {backgroundStyle ? (
        <sprite {...backgroundStyle} targetWidth={viewportWidth} targetHeight={viewportHeight} interactive={false} />
      ) : null}
      <input
        ref={inputRef}
        x={0}
        y={0}
        width={viewportWidth}
        height={viewportHeight}
        paddingX={paddingX}
        paddingY={paddingY}
        verticalAlign={verticalAlign ?? defaultVerticalAlign}
        multiline={multiline}
        value={controlledValue}
        disabled={disabled}
        readOnly={readOnly}
        secureTextEntry={secureTextEntry}
        placeholder={placeholder}
        placeholderColor={placeholderColor}
        caretColor={caret?.color}
        caretWidth={caret?.width}
        caretBlinkInterval={caret?.blinkInterval}
        selectionColor={selectionColor}
        interactive={disabled ? false : interactive}
        cursor={cursor}
        {...textStyle}
        onInput={handleInput}
        onChange={handleChange}
        onSelectionChange={handleSelectionChange}
        onFocus={handleFocus}
        onBlur={handleBlur}
        onCompositionStart={handleCompositionStart}
        onCompositionUpdate={handleCompositionUpdate}
        onCompositionEnd={handleCompositionEnd}
      />
    </container>
  );
});

export const Input = forwardRef<InputHandle, InputProps>(function Input(props, ref) {
  return <TextInputBase {...props} ref={ref} multiline={false} defaultVerticalAlign="center" />;
});
