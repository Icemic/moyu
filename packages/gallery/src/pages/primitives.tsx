import { useLingui } from '@lingui/react/macro';
import { Select, Slider } from '@momoyu-ink/kit';
import { useState } from 'react';
import { DemoChip, Panel } from '../components/chrome';
import {
  BUTTON_TEXT_STYLE,
  COLOR,
  chipSprite,
  ITEM_COLORS,
  SELECT_LIST,
  SELECT_OPTION,
  SELECT_TRIGGER,
  SLIDER_THUMB,
  SLIDER_TRACK,
  TEXT,
} from '../theme';

type TextPrintMode = 'instant' | 'typewriter' | 'printer';

function TextStylesPanel() {
  const { t } = useLingui();
  const [interactionState, setInteractionState] = useState('idle');

  return (
    <Panel title={t`Text 文本样式`} width={736} height={500} note={t`完善的排版、富文本渲染，可交互区。`}>
      <vbox gap={18}>
        <text text={t`默认文本样式 Default 30px`} fontSize={30} fillColor={COLOR.text} />
        <text
          text={t`描边与阴影 Stroke & Shadow`}
          fontSize={34}
          fillColor={ITEM_COLORS[0]}
          stroke
          strokeColor="#101725"
          strokeWidth={3}
          shadow
          shadowColor="#000000aa"
          shadowOffsetX={2}
          shadowOffsetY={3}
          shadowBlur={4}
        />
        <hbox gap={18}>
          <text text={t`多彩`} fontSize={28} fillColor={ITEM_COLORS[0]} />
          <text text={t`填充`} fontSize={28} fillColor={ITEM_COLORS[1]} />
          <text text={t`颜色`} fontSize={28} fillColor={ITEM_COLORS[2]} />
          <text text={t`展示`} fontSize={28} fillColor={ITEM_COLORS[3]} />
        </hbox>
        <text
          text={t`固定宽度文本框：设定 boxWidth 后，这段文字会在到达宽度上限时自动换行，并可通过 lineHeight 控制行距。`}
          fontSize={22}
          fillColor={COLOR.caption}
          boxWidth={660}
        />
        <text
          text={
            t`试试移入或点击` +
            `<link id="gallery-interaction" target="https://momoyu.ink"><color=${interactionState === 'enter' ? '#007bff' : interactionState === 'down' ? '#28a745' : '#6c757d'}>` +
            t`这段交互文本` +
            `</color></link>` +
            t`以查看交互状态变化。`
          }
          fontSize={26}
          fillColor={COLOR.accent}
          boxWidth={660}
          interactive
          onInteraction={({ id: _, kind }) => {
            if (kind === 'enter') {
              setInteractionState('enter');
            } else if (kind === 'leave') {
              setInteractionState('idle');
            } else if (kind === 'down') {
              setInteractionState('down');
            } else if (kind === 'up') {
              setInteractionState('idle');
            }
          }}
        />
      </vbox>
    </Panel>
  );
}

function TransformPanel() {
  const { t } = useLingui();
  const [transformed, setTransformed] = useState(false);

  return (
    <Panel
      title={t`Container 变换`}
      width={736}
      height={380}
      note={t`x / scale / rotation 作用于整个子树；点击色块切换两组目标值。`}
    >
      <clip width={696} height={260}>
        <container
          label="testaaa"
          x={transformed ? 460 : 140}
          y={130}
          scale={transformed ? 1.3 : 1}
          rotation={transformed ? 0.15 : 0}
          interactive
          cursor="pointer"
          onClick={(event) => {
            event.stopPropagation();
            setTransformed((value) => !value);
          }}
        >
          <DemoChip label={t`点击切换变换`} width={220} height={88} color={ITEM_COLORS[1]} />
        </container>
      </clip>
      <text
        {...TEXT.body}
        text={t`当前目标：x=${transformed ? 460 : 140} · scale=${transformed ? 1.3 : 1.0} · rotation=${transformed ? 0.15 : 0}`}
        x={20}
        y={336}
      />
    </Panel>
  );
}

function TextPrintingPanel() {
  const { t } = useLingui();
  const [printMode, setPrintMode] = useState<TextPrintMode>('typewriter');
  const [printSpeedValue, setPrintSpeedValue] = useState(19 / 59);
  const [playbackKey, setPlaybackKey] = useState(0);
  const printSpeed = Math.round(1 + printSpeedValue * 59);

  const replay = () => {
    setPlaybackKey((key) => key + 1);
  };

  return (
    <Panel
      title={t`Text 文本打印`}
      width={1504}
      height={330}
      note={t`printMode 控制打印方式，printSpeed 控制逐字或逐行打印速度。`}
    >
      <hbox gap={40}>
        <vbox gap={14}>
          <text {...TEXT.caption} text={t`printMode`} />
          <Select
            zIndex={3}
            value={printMode}
            onValueChange={(value) => {
              setPrintMode(value as TextPrintMode);
              replay();
            }}
            options={[
              { text: 'instant', value: 'instant' },
              { text: 'typewriter', value: 'typewriter' },
              { text: 'printer', value: 'printer' },
            ]}
            trigger={SELECT_TRIGGER}
            list={SELECT_LIST}
            option={SELECT_OPTION}
            textStyle={BUTTON_TEXT_STYLE}
          />
          <text {...TEXT.caption} text={t`printSpeed：${printSpeed}`} />
          <Slider
            value={printSpeedValue}
            onValueChange={setPrintSpeedValue}
            onValueCommit={replay}
            track={SLIDER_TRACK}
            thumb={SLIDER_THUMB}
          />
        </vbox>
        <sprite
          {...chipSprite(COLOR.panelTint)}
          targetWidth={1064}
          targetHeight={200}
          interactive
          cursor="pointer"
          onClick={(event) => {
            event.stopPropagation();
            replay();
          }}
        >
          <text
            key={`${printMode}-${playbackKey}`}
            // This sample copy intentionally stays in original text and is excluded from i18n.
            text={
              '我们所经历的每个平凡的日常，也许就是连续发生的奇迹。\n日々私たちが過ごしている日常は、実は、奇跡の連続なのかもしれない。'
            }
            x={28}
            y={24}
            fontSize={28}
            lineHeight={1.5}
            boxWidth={1008}
            boxHeight={200}
            fillColor={COLOR.text}
            printMode={printMode}
            printSpeed={printSpeed}
          />
        </sprite>
      </hbox>
    </Panel>
  );
}

function TextEllipsisPanel() {
  const { t } = useLingui();
  const [expanded, setExpanded] = useState(false);
  const [blockLayout, setBlockLayout] = useState<{
    height: number;
    marker?: { right: number; top: number };
  }>({ height: 0 });

  // This sample copy intentionally stays in original text and is excluded from i18n.
  const sample =
    '入夜后，灯塔的光扫过海面。码头上只剩最后一艘渡船，船长正招呼旅客登船。远处的钟声响起，岸上的灯一盏接一盏地熄灭了。海风吹过木质栈桥，缆绳轻轻摩擦着柱子，等待启航的最后一刻。';
  const boxWidth = 660;
  const collapsedHeight = 72;
  const blockOffset = 72;
  const toggleLabel = expanded ? t`收起` : t`展开`;
  const marker = blockLayout.marker;
  const blockProps = expanded
    ? {}
    : { boxHeight: collapsedHeight, blockEllipsis: { text: '……', offset: blockOffset } };

  return (
    <Panel
      title={t`Text 文本省略`}
      width={1504}
      height={368}
      note={t`支持单行超宽、多行限行与定高省略，并可在行尾预留位置放置交互控件。`}
    >
      <hbox gap={40}>
        <vbox gap={18}>
          <vbox gap={8}>
            <text {...TEXT.caption} text={t`单行超宽省略`} />
            <sprite {...chipSprite(COLOR.panelTint)} targetWidth={700} targetHeight={60}>
              <text
                text={sample}
                x={20}
                y={14}
                fontSize={22}
                lineHeight={1.5}
                boxWidth={boxWidth}
                textWrap="no-wrap"
                inlineEllipsis="……"
                fillColor={COLOR.text}
              />
            </sprite>
          </vbox>

          <vbox gap={8}>
            <text {...TEXT.caption} text={t`多行限行省略（最多 2 行）`} />
            <sprite {...chipSprite(COLOR.panelTint)} targetWidth={700} targetHeight={96}>
              <text
                text={sample}
                x={20}
                y={14}
                fontSize={22}
                lineHeight={1.5}
                boxWidth={boxWidth}
                maxLines={2}
                blockEllipsis="……"
                fillColor={COLOR.text}
              />
            </sprite>
          </vbox>
        </vbox>

        <vbox gap={8}>
          <text {...TEXT.caption} text={t`行尾预留空间 · 展开 / 收起`} />
          <sprite {...chipSprite(COLOR.panelTint)} targetWidth={700} targetHeight={expanded ? 200 : 100}>
            <container x={20} y={14}>
              <text
                text={sample}
                fontSize={22}
                lineHeight={1.5}
                boxWidth={boxWidth}
                {...blockProps}
                fillColor={COLOR.text}
                onTextLayout={(event) => {
                  const first = event.ellipses[0];
                  const nextMarker = first ? { right: first.rect.right, top: first.rect.top } : undefined;
                  setBlockLayout((prev) => {
                    const prevMarker = prev.marker;
                    const sameMarker =
                      prevMarker?.right === nextMarker?.right && prevMarker?.top === nextMarker?.top;
                    if (prev.height === event.height && sameMarker) {
                      return prev;
                    }
                    return { height: event.height, marker: nextMarker };
                  });
                }}
              />
              {expanded || marker ? (
                <text
                  text={toggleLabel}
                  fontSize={22}
                  lineHeight={1.5}
                  fillColor={COLOR.accent}
                  x={expanded ? 0 : marker!.right + 12}
                  y={expanded ? blockLayout.height + 6 : marker!.top}
                  interactive
                  cursor="pointer"
                  onClick={(event) => {
                    event.stopPropagation();
                    setExpanded((value) => !value);
                  }}
                />
              ) : null}
            </container>
          </sprite>
        </vbox>
      </hbox>
    </Panel>
  );
}

function SpritePanel() {
  const { t } = useLingui();

  return (
    <Panel
      title={t`Sprite 精灵`}
      width={1504}
      height={430}
      note={t`area 裁剪源图区域；nineslice 保持边角不变形地拉伸。`}
    >
      <hbox gap={32}>
        <vbox gap={16} alignItems="center">
          <text {...TEXT.caption} text={t`完整原图 250x240`} />
          <sprite src="images/sample.png" />
        </vbox>

        <vbox gap={16} alignItems="center">
          <text {...TEXT.caption} text={t`area：从中间截取`} />
          <sprite src="images/sample.png" area={[0.1, 0.2, 0.9, 0.8]} />
        </vbox>

        <vbox gap={16} alignItems="center">
          <text {...TEXT.caption} text={t`九宫格：圆角与描边不随拉伸变形，线条不模糊`} />
          <sprite {...chipSprite(ITEM_COLORS[0])} targetWidth={440} targetHeight={80}>
            <text text="440×80" fontSize={20} fillColor="#ffffff" anchor={[0.5, 0.5]} pivot={[0.5, 0.5]} />
          </sprite>
          <sprite {...chipSprite(ITEM_COLORS[0])} targetWidth={200} targetHeight={100}>
            <text text="200×100" fontSize={20} fillColor="#ffffff" anchor={[0.5, 0.5]} pivot={[0.5, 0.5]} />
          </sprite>
        </vbox>
      </hbox>
    </Panel>
  );
}

const NINESLICE_MODES = ['stretch', 'repeat', 'mirror', 'blank'] as const;

/** All four nineslice fill modes side by side on the same source image. */
function NinesliceModePanel() {
  const { t } = useLingui();

  return (
    <Panel
      title={t`九宫格填充模式`}
      width={1300}
      height={320}
      note={t`同一张源图，targetWidth 300 / targetHeight 150：repeat 与 mirror 保持图案原始尺寸平铺，blank 不绘制中心。`}
    >
      <hbox gap={16} x={8} y={10}>
        {NINESLICE_MODES.map((mode) => (
          <vbox key={mode} gap={12} alignItems="center">
            <sprite
              label={`nineslice-${mode}`}
              src="images/nineslice_modes.png"
              mode="nineslice"
              bounds={[0.25, 0.25, 0.25, 0.25]}
              targetWidth={300}
              targetHeight={150}
              nineSliceMode={mode}
            />
            <text {...TEXT.caption} text={mode} />
          </vbox>
        ))}
      </hbox>
    </Panel>
  );
}

/**
 * alphaHitTest demo: a ring sprite on top of an opaque plate. Clicking the
 * transparent corners hits the plate only when the ring tests the texture alpha.
 */
function AlphaHitTestPanel() {
  const { t } = useLingui();

  const stack = (labelPrefix: string, title: string, alphaHitTest: boolean) => (
    <vbox gap={16} alignItems="center">
      <text {...TEXT.caption} text={title} />
      <container>
        <sprite
          {...chipSprite(ITEM_COLORS[0])}
          label={`${labelPrefix}-plate`}
          targetWidth={100}
          targetHeight={100}
          interactive
          cursor="default"
        />
        <sprite
          label={`${labelPrefix}-ring`}
          src="images/ring.png"
          scale={2}
          interactive
          cursor="pointer"
          alphaHitTest={alphaHitTest}
        />
      </container>
    </vbox>
  );

  return (
    <Panel
      title={t`Sprite 像素级命中`}
      width={544 - 64}
      height={320}
      note={t`点击圆环四角的透明区域：左侧 alphaHitTest 命中底板，右侧默认只按矩形判定，始终命中圆环。`}
    >
      <hbox gap={72} x={32}>
        {stack('alpha', t`alphaHitTest 开启`, true)}
        {stack('rect', t`默认（矩形判定）`, false)}
      </hbox>
    </Panel>
  );
}

function AnimationPanel() {
  const { t } = useLingui();

  return (
    <Panel title={t`Animation 帧动画`} width={480} height={320} note={t`APNG 格式帧动画；tint 同样作用于动画帧。`}>
      <hbox gap={100} y={32} width={480} justifyContent="center">
        <vbox gap={32} alignItems="center">
          {/* The frames are white, which disappears on the light appearance; both samples
              tint the same asset, so they start from one visible grey. */}
          <animation src="images/cursor.png" format="apng" tint="#A8B0AE" pivot={[0.5, 0.5]} scale={2} />
          <text {...TEXT.caption} text={t`浅灰`} />
        </vbox>
        <vbox gap={32} alignItems="center">
          {/* Fixed gold: this sample demonstrates the tint itself, so it must not follow
              the theme accent. A light-grey base keeps the result close to gold. */}
          <animation src="images/cursor.png" format="apng" tint="#C9A24A" pivot={[0.5, 0.5]} scale={2} />
          <text {...TEXT.caption} text={t`tint 金色`} />
        </vbox>
      </hbox>
    </Panel>
  );
}

function ClipPanel() {
  const { t } = useLingui();

  return (
    <Panel title={t`Clip 裁剪`} width={480} height={320} note={t`只有落在 440×260 视口内的内容会被绘制。`}>
      <clip width={440} height={260}>
        <text text={t`被裁剪的内容`} fontSize={64} fillColor={ITEM_COLORS[3]} x={180} rotation={0.08} />
        <text
          text={t`这段文字超出了裁剪区域的右边界和下边界，超出的部分不会显示。`}
          fontSize={22}
          fillColor={COLOR.text}
          boxWidth={440}
          y={120}
        />
      </clip>
    </Panel>
  );
}

export function PrimitivesPage() {
  return (
    <container>
      <vbox gap={32}>
        <hbox gap={32}>
          <TextStylesPanel />
          <TransformPanel />
        </hbox>
        <TextPrintingPanel />
        <TextEllipsisPanel />
        <hbox gap={32}>
          <SpritePanel />
        </hbox>
        <hbox gap={32}>
          <NinesliceModePanel />
        </hbox>
        <hbox gap={32}>
          <AlphaHitTestPanel />
          <AnimationPanel />
          <ClipPanel />
        </hbox>
      </vbox>
    </container>
  );
}
