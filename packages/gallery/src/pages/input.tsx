import { useLingui } from '@lingui/react/macro';
import { Button, type InputChangeSource, type InputHandle, type InputState, Input, TextArea } from '@momoyu-ink/kit';
import { useRef, useState } from 'react';
import { Panel } from '../components/chrome';
import { BUTTON_SPRITE, BUTTON_TEXT_STYLE, COLOR, INPUT_BACKGROUND, INPUT_CARET, TEXT } from '../theme';

// Getters keep these live across appearance mode switches.
const INPUT_TEXT_STYLE = {
  fontSize: 28,
  // Typed spaces are content, so keep them instead of collapsing them away.
  whiteSpace: 'preserve',
  get fillColor() {
    return COLOR.text;
  },
} as const;

const PLACEHOLDER_COLOR = COLOR.dim;

function stateSummary(state: InputState): string {
  return `value="${state.value}" · display="${state.value}${state.compositionText}" · selection=${state.selection.anchor}..${state.selection.focus} · composition="${state.compositionText}" · undo=${state.canUndo} · redo=${state.canRedo}`;
}

export function InputPage() {
  const { t } = useLingui();
  const basicInputRef = useRef<InputHandle>(null);
  const [controlledValue, setControlledValue] = useState(t`受控初始值`);
  const [controlledState, setControlledState] = useState<InputState | null>(null);
  const [readOnly, setReadOnly] = useState(true);
  const [disabled, setDisabled] = useState(true);
  const [lastEvent, setLastEvent] = useState(t`等待输入事件`);

  const recordEvent = (name: string, state: InputState, source?: InputChangeSource) => {
    setLastEvent(`${name}${source ? ` (${source})` : ''} · ${stateSummary(state)}`);
  };

  return (
    <vbox gap={24}>
      <Panel
        title={t`基础输入与 IME`}
        width={1504}
        height={590}
        note={t`支持任意位置光标、选区、拖拽、双击选词、三击选行、剪贴板、撤销/重做、键盘导航和中文输入法候选窗。`}
      >
        <vbox gap={18}>
          <text {...TEXT.caption} text={t`非受控输入（autoFocus）`} />
          <Input
            ref={basicInputRef}
            defaultValue="Moyu <纯文本> "
            placeholder={t`请输入内容`}
            placeholderColor={PLACEHOLDER_COLOR}
            autoFocus
            width={700}
            height={60}
            paddingX={16}
            textStyle={INPUT_TEXT_STYLE}
            background={INPUT_BACKGROUND}
            caret={INPUT_CARET}
            onFocus={(state) => recordEvent('focus', state)}
            onBlur={(state) => recordEvent('blur', state)}
            onInput={(state) => recordEvent('input', state)}
            onSelectionChange={(state) => recordEvent('selectionChange', state)}
            onChange={(state, source) => recordEvent('change', state, source)}
            onCompositionStart={(state) => recordEvent('compositionStart', state)}
            onCompositionUpdate={(state) => recordEvent('compositionUpdate', state)}
            onCompositionEnd={(state) => recordEvent('compositionEnd', state)}
          />
          <hbox gap={12}>
            <Button
              sprite={{ ...BUTTON_SPRITE, targetWidth: 160, targetHeight: 48 }}
              text="Copy"
              textStyle={BUTTON_TEXT_STYLE}
              onPress={() => basicInputRef.current?.copy()}
            />
            <Button
              sprite={{ ...BUTTON_SPRITE, targetWidth: 160, targetHeight: 48 }}
              text="Cut"
              textStyle={BUTTON_TEXT_STYLE}
              onPress={() => basicInputRef.current?.cut()}
            />
            <Button
              sprite={{ ...BUTTON_SPRITE, targetWidth: 160, targetHeight: 48 }}
              text="Paste"
              textStyle={BUTTON_TEXT_STYLE}
              onPress={() => basicInputRef.current?.paste()}
            />
            <Button
              sprite={{ ...BUTTON_SPRITE, targetWidth: 160, targetHeight: 48 }}
              text="Undo"
              textStyle={BUTTON_TEXT_STYLE}
              onPress={() => basicInputRef.current?.undo()}
            />
            <Button
              sprite={{ ...BUTTON_SPRITE, targetWidth: 160, targetHeight: 48 }}
              text="Redo"
              textStyle={BUTTON_TEXT_STYLE}
              onPress={() => basicInputRef.current?.redo()}
            />
            <Button
              sprite={{ ...BUTTON_SPRITE, targetWidth: 200, targetHeight: 48 }}
              text="Clear History"
              textStyle={BUTTON_TEXT_STYLE}
              onPress={() => basicInputRef.current?.clearHistory()}
            />
          </hbox>
          <text {...TEXT.caption} text={t`第二个输入框（用于焦点切换与选区）`} />
          <Input
            defaultValue={t`第二个输入框`}
            width={700}
            height={60}
            paddingX={16}
            textStyle={INPUT_TEXT_STYLE}
            background={INPUT_BACKGROUND}
            caret={INPUT_CARET}
            onFocus={(state) => recordEvent('focus', state)}
            onBlur={(state) => recordEvent('blur', state)}
            onChange={(state, source) => recordEvent('change', state, source)}
            onSelectionChange={(state) => recordEvent('selectionChange', state)}
          />
          <text {...TEXT.caption} text={lastEvent} parseMarkup={false} boxWidth={1420} />
        </vbox>
      </Panel>

      <Panel
        title={t`多行文本与长文本滚动`}
        width={1504}
        height={420}
        note={t`TextArea 支持 Enter 换行、软换行、跨行选区与垂直滚动；单行输入框应水平滚动保持光标可见。`}
      >
        <hbox gap={48}>
          <vbox gap={18}>
            <text {...TEXT.caption} text={t`多行 TextArea`} />
            <TextArea
              defaultValue={'第一行内容\n第二行较长文本用于测试软换行与跨行选择以及滚动跟随光标。'}
              placeholder={t`请输入多行内容`}
              placeholderColor={PLACEHOLDER_COLOR}
              width={700}
              height={180}
              paddingX={16}
              paddingY={12}
              textStyle={INPUT_TEXT_STYLE}
              background={INPUT_BACKGROUND}
              caret={INPUT_CARET}
              onFocus={(state) => recordEvent('focus', state)}
              onBlur={(state) => recordEvent('blur', state)}
              onChange={(state, source) => recordEvent('change', state, source)}
              onSelectionChange={(state) => recordEvent('selectionChange', state)}
            />
          </vbox>
          <vbox gap={18}>
            <text {...TEXT.caption} text={t`长文本单行滚动`} />
            <Input
              defaultValue={t`这是一段很长很长的单行文本，用于验证水平滚动跟随光标以及点击命中位置`}
              width={700}
              height={60}
              paddingX={16}
              textStyle={INPUT_TEXT_STYLE}
              background={INPUT_BACKGROUND}
              caret={INPUT_CARET}
            />
            <text {...TEXT.caption} text={t`密码遮蔽`} />
            <Input
              defaultValue="secret-value"
              secureTextEntry
              width={700}
              height={60}
              paddingX={16}
              textStyle={INPUT_TEXT_STYLE}
              background={INPUT_BACKGROUND}
              caret={INPUT_CARET}
              onChange={(state, source) => recordEvent('change', state, source)}
            />
          </vbox>
        </hbox>
      </Panel>

      <Panel
        title={t`变换后的候选窗位置`}
        width={1504}
        height={300}
        note={t`使用 Microsoft 拼音输入时，候选窗应跟随缩放、旋转后的文字与选区位置。`}
      >
        <container x={180} y={80} scale={1.2} rotation={-0.04}>
          <Input
            defaultValue="Transform IME "
            width={700}
            height={60}
            paddingX={16}
            textStyle={INPUT_TEXT_STYLE}
            background={INPUT_BACKGROUND}
            caret={INPUT_CARET}
          />
        </container>
      </Panel>

      <Panel
        title={t`受控、只读与禁用`}
        width={1504}
        height={560}
        note={t`受控值应跟随 onChange 回写；只读可聚焦、选择和复制但不能编辑；点击禁用输入会清除当前焦点。`}
      >
        <hbox gap={48}>
          <vbox gap={18}>
            <text {...TEXT.caption} text={t`受控输入`} />
            <Input
              value={controlledValue}
              width={700}
              height={60}
              paddingX={16}
              textStyle={INPUT_TEXT_STYLE}
              background={INPUT_BACKGROUND}
              caret={INPUT_CARET}
              onInput={setControlledState}
              onChange={(state) => {
                setControlledValue(state.value);
                setControlledState(state);
              }}
            />
            <Button
              sprite={{ ...BUTTON_SPRITE, targetWidth: 320, targetHeight: 52 }}
              text={t`程序设置受控值`}
              textStyle={BUTTON_TEXT_STYLE}
              onPress={() => setControlledValue(t`由外部状态设置`)}
            />
            <text
              {...TEXT.caption}
              text={controlledState ? stateSummary(controlledState) : `value="${controlledValue}"`}
              parseMarkup={false}
              boxWidth={700}
            />
          </vbox>
          <vbox gap={18}>
            <text {...TEXT.caption} text={t`readOnly：允许聚焦和选择，不允许输入`} />
            <Input
              defaultValue={t`只读内容`}
              readOnly={readOnly}
              width={700}
              height={60}
              paddingX={16}
              textStyle={INPUT_TEXT_STYLE}
              background={INPUT_BACKGROUND}
              caret={INPUT_CARET}
            />
            <Button
              sprite={{ ...BUTTON_SPRITE, targetWidth: 320, targetHeight: 52 }}
              text={readOnly ? t`切换为可编辑` : t`切换为只读`}
              textStyle={BUTTON_TEXT_STYLE}
              onPress={() => setReadOnly((current) => !current)}
            />
            <text {...TEXT.caption} text={t`disabled：点击后不获得焦点`} />
            <Input
              defaultValue={t`禁用内容`}
              disabled={disabled}
              opacity={disabled ? 0.5 : 1}
              width={700}
              height={60}
              paddingX={16}
              textStyle={INPUT_TEXT_STYLE}
              background={INPUT_BACKGROUND}
              caret={INPUT_CARET}
            />
            <Button
              sprite={{ ...BUTTON_SPRITE, targetWidth: 320, targetHeight: 52 }}
              text={disabled ? t`启用输入框` : t`禁用输入框`}
              textStyle={BUTTON_TEXT_STYLE}
              onPress={() => setDisabled((current) => !current)}
            />
          </vbox>
        </hbox>
      </Panel>
    </vbox>
  );
}
