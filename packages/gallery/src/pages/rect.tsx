import { useLingui } from '@lingui/react/macro';
import { animated, BoxShadow, resolveBoxShadowPreset, useSpring } from '@momoyu-ink/kit';
import { useState } from 'react';
import { Panel } from '../components/chrome';
import { COLOR, ITEM_COLORS, TEXT } from '../theme';

const BATCH_CARD_COUNT = 50;
const BATCH_CARD_INDICES = Array.from({ length: BATCH_CARD_COUNT }, (_, i) => i);

function FillsAndRadiiPanel() {
  const { t } = useLingui();

  return (
    <Panel
      title={t`填充、渐变与四角圆角`}
      width={736}
      height={320}
      note={t`纯色 / 线性渐变 / 径向渐变（最多 4 停靠点）、四角独立圆角与自动包裹子节点尺寸。`}
    >
      <vbox gap={18}>
        <hbox gap={18} alignItems="center">
          <rect width={150} height={84} borderRadius={12} backgroundColor={ITEM_COLORS[0]}>
            <text text="Solid" fontSize={20} fillColor="#ffffff" anchor={[0.5, 0.5]} pivot={[0.5, 0.5]} />
          </rect>
          <rect
            width={160}
            height={84}
            borderRadius={[24, 6, 24, 6]}
            gradient={{
              type: 'linear',
              angle: 135,
              stops: [
                { color: '#3b82f6' },
                { color: '#8b5cf6', position: 0.5 },
                { color: '#ec4899' },
              ],
            }}
          >
            <text text="Linear 135°" fontSize={18} fillColor="#ffffff" anchor={[0.5, 0.5]} pivot={[0.5, 0.5]} />
          </rect>
          <rect
            width={150}
            height={84}
            borderRadius={16}
            gradient={{
              type: 'radial',
              center: [0.35, 0.35],
              radius: 1.4,
              stops: [
                { color: '#fde047' },
                { color: '#f97316', position: 0.55 },
                { color: '#be123c' },
              ],
            }}
          >
            <text text="Radial" fontSize={20} fillColor="#ffffff" anchor={[0.5, 0.5]} pivot={[0.5, 0.5]} />
          </rect>
          <rect width={84} height={84} borderRadius={999} backgroundColor={ITEM_COLORS[2]}>
            <text text="Circle" fontSize={18} fillColor="#ffffff" anchor={[0.5, 0.5]} pivot={[0.5, 0.5]} />
          </rect>
        </hbox>
        <hbox gap={18} alignItems="center">
          <rect borderRadius={999} backgroundColor={COLOR.accent}>
            <hbox paddingX={24} paddingY={12}>
              <text text={t`自动包裹子节点的胶囊`} fontSize={20} fillColor="#ffffff" />
            </hbox>
          </rect>
          <rect
            borderRadius={[16, 16, 4, 16]}
            backgroundColor={ITEM_COLORS[3]}
            borderWidth={1}
            borderColor="rgba(255,255,255,0.35)"
          >
            <hbox paddingX={20} paddingY={12}>
              <text text={t`自适应气泡角`} fontSize={20} fillColor="#ffffff" />
            </hbox>
          </rect>
        </hbox>
      </vbox>
    </Panel>
  );
}

function BordersAndHitTestPanel() {
  const { t } = useLingui();
  const [hits, setHits] = useState(0);

  return (
    <Panel
      title={t`四边独立描边与圆角命中测试`}
      width={736}
      height={320}
      note={t`border-box 描边语义；点击大圆角矩形四角透明区域不会计入命中次数。`}
    >
      <vbox gap={18}>
        <hbox gap={18} alignItems="center">
          <rect
            width={160}
            height={76}
            borderRadius={12}
            backgroundColor={COLOR.surface}
            borderWidth={2}
            borderColor={COLOR.accent}
          >
            <text text="Uniform 2px" fontSize={18} fillColor={COLOR.text} anchor={[0.5, 0.5]} pivot={[0.5, 0.5]} />
          </rect>
          <rect
            width={180}
            height={76}
            backgroundColor={COLOR.surface}
            borderWidth={[0, 0, 2, 0]}
            borderColor={COLOR.accent}
          >
            <text text="Bottom Divider" fontSize={18} fillColor={COLOR.text} anchor={[0.5, 0.5]} pivot={[0.5, 0.5]} />
          </rect>
          <rect
            width={180}
            height={76}
            borderRadius={[4, 12, 12, 4]}
            backgroundColor={COLOR.surface}
            borderWidth={[1, 1, 1, 5]}
            borderColor={ITEM_COLORS[1]}
          >
            <text text="Left Accent" fontSize={18} fillColor={COLOR.text} anchor={[0.5, 0.5]} pivot={[0.5, 0.5]} />
          </rect>
        </hbox>
        <hbox gap={20} alignItems="center">
          <rect
            width={220}
            height={92}
            borderRadius={46}
            backgroundColor={ITEM_COLORS[0]}
            borderWidth={2}
            borderColor="#ffffff"
            interactive
            cursor="pointer"
            onClick={(event) => {
              event.stopPropagation();
              setHits((v) => v + 1);
            }}
          >
            <text text={t`点击胶囊内部`} fontSize={20} fillColor="#ffffff" anchor={[0.5, 0.5]} pivot={[0.5, 0.5]} />
          </rect>
          <text {...TEXT.body} text={t`圆角 SDF 命中次数：${hits}`} />
        </hbox>
      </vbox>
    </Panel>
  );
}

function ShadowsAndAnimationPanel() {
  const { t } = useLingui();
  const [elevated, setElevated] = useState(false);
  const animStyle = useSpring({
    y: elevated ? -6 : 0,
    scale: elevated ? 1.04 : 1,
    borderRadius: elevated ? 24 : 12,
  });

  const presetShadows = resolveBoxShadowPreset({ elevation: elevated ? 'lg' : 'sm', theme: 'dark' });

  return (
    <Panel
      title={t`内外阴影、<BoxShadow> 兼容与 animated.rect`}
      width={736}
      height={320}
      note={t`<BoxShadow> 已底层切到 <rect>；点击右侧卡片体验弹簧抬升与圆角过渡。`}
    >
      <hbox gap={28} x={8} y={16} alignItems="center">
        <container>
          <BoxShadow width={170} height={104} borderRadius={14} elevation="md" theme="dark" cutout />
          <rect
            width={170}
            height={104}
            borderRadius={14}
            backgroundColor={COLOR.surface}
            borderWidth={1}
            borderColor={COLOR.accent}
          >
            <text text="<BoxShadow>" fontSize={18} fillColor={COLOR.text} anchor={[0.5, 0.5]} pivot={[0.5, 0.5]} />
          </rect>
        </container>

        <rect
          width={170}
          height={104}
          borderRadius={14}
          backgroundColor={COLOR.surface}
          borderWidth={2}
          borderColor={ITEM_COLORS[2]}
          shadows={[
            {
              offsetX: 0,
              offsetY: 6,
              blur: 14,
              spread: 0,
              color: 'rgba(0, 0, 0, 0.4)',
              inset: true,
              cutout: false,
            },
          ]}
        >
          <text text="Inset Shadow" fontSize={18} fillColor={COLOR.text} anchor={[0.5, 0.5]} pivot={[0.5, 0.5]} />
        </rect>

        <animated.rect
          width={200}
          height={104}
          y={animStyle.y}
          scale={animStyle.scale}
          borderRadius={animStyle.borderRadius}
          backgroundColor={elevated ? ITEM_COLORS[0] : COLOR.surface}
          borderWidth={1}
          borderColor={COLOR.accent}
          shadows={presetShadows}
          interactive
          cursor="pointer"
          onClick={(event) => {
            event.stopPropagation();
            setElevated((v) => !v);
          }}
        >
          <text
            text={elevated ? t`已抬升（点击复位）` : t`点击体验 animated.rect`}
            fontSize={17}
            fillColor={elevated ? '#ffffff' : COLOR.text}
            anchor={[0.5, 0.5]}
            pivot={[0.5, 0.5]}
          />
        </animated.rect>
      </hbox>
    </Panel>
  );
}

function SpriteAndClipRoundingPanel() {
  const { t } = useLingui();
  const [innerHits, setInnerHits] = useState(0);

  return (
    <Panel
      title={t`Sprite 四角圆角与 Clip 离屏圆角裁剪`}
      width={736}
      height={320}
      note={t`左侧顶部圆角封面零离屏；右侧圆角 <clip> 裁切整棵子树并拒绝圆角外点击。`}
    >
      <hbox gap={32} alignItems="start">
        <vbox gap={8}>
          <rect
            width={220}
            height={176}
            borderRadius={16}
            backgroundColor={COLOR.surface}
            borderWidth={1}
            borderColor="rgba(128,128,128,0.28)"
          >
            <sprite
              src="images/sample.png"
              targetWidth={220}
              targetHeight={124}
              fit="cover"
              borderRadius={[16, 16, 0, 0]}
            />
            <text x={14} y={138} text={t`[16, 16, 0, 0] 零离屏封面`} fontSize={16} fillColor={COLOR.text} />
          </rect>
        </vbox>

        <vbox gap={10}>
          <clip width={220} height={140} borderRadius={[28, 8, 28, 8]}>
            <rect
              width={220}
              height={140}
              backgroundColor={ITEM_COLORS[1]}
              interactive
              cursor="pointer"
              onClick={(event) => {
                event.stopPropagation();
                setInnerHits((v) => v + 1);
              }}
            >
              <sprite
                src="images/sample.png"
                targetWidth={220}
                targetHeight={140}
                fit="cover"
                opacity={0.85}
              />
              <rect x={16} y={16} width={104} height={32} borderRadius={16} backgroundColor="rgba(0,0,0,0.6)">
                <text text="Clipped" fontSize={16} fillColor="#ffffff" anchor={[0.5, 0.5]} pivot={[0.5, 0.5]} />
              </rect>
            </rect>
          </clip>
          <text {...TEXT.body} text={t`圆角 Clip 内命中次数：${innerHits}`} />
        </vbox>
      </hbox>
    </Panel>
  );
}

function BatchingGridPanel() {
  const { t } = useLingui();
  const cardShadows = resolveBoxShadowPreset({ elevation: 'sm', theme: 'dark', cutout: true });

  return (
    <Panel
      title={t`50 卡片嵌套网格（遮挡分层合批验收）`}
      width={1504}
      height={740}
      note={t`50 × (外阴影 + rect 卡片 + 子 rect 角标 + 封面 sprite + text)，互不重叠时由合批器跨卡片自动合并阴影与矩形。`}
    >
      <container>
        {BATCH_CARD_INDICES.map((index) => {
          const col = index % 10;
          const row = Math.floor(index / 10);
          const x = col * 146 + 4;
          const y = row * 124 + 4;
          const accent = ITEM_COLORS[index % ITEM_COLORS.length];

          return (
            <rect
              key={index}
              x={x}
              y={y}
              width={136}
              height={112}
              borderRadius={10}
              backgroundColor={COLOR.surface}
              borderWidth={1}
              borderColor="rgba(128,128,128,0.22)"
              shadows={cardShadows}
            >
              <sprite
                src="images/sample.png"
                x={6}
                y={6}
                targetWidth={124}
                targetHeight={66}
                fit="cover"
                borderRadius={[6, 6, 0, 0]}
              />
              <rect x={10} y={10} width={38} height={20} borderRadius={10} backgroundColor={accent}>
                <text
                  text={`#${index + 1}`}
                  fontSize={12}
                  fillColor="#ffffff"
                  anchor={[0.5, 0.5]}
                  pivot={[0.5, 0.5]}
                />
              </rect>
              <text x={8} y={80} text={`Card ${index + 1}`} fontSize={16} fillColor={COLOR.text} />
            </rect>
          );
        })}
      </container>
    </Panel>
  );
}

export function RectPage() {
  return (
    <vbox gap={24}>
      <hbox gap={32}>
        <FillsAndRadiiPanel />
        <BordersAndHitTestPanel />
      </hbox>
      <hbox gap={32}>
        <ShadowsAndAnimationPanel />
        <SpriteAndClipRoundingPanel />
      </hbox>
      <BatchingGridPanel />
    </vbox>
  );
}
