import { createRoot } from '@momoyu-ink/kit';
import { useState } from 'react';
import type BunnyMark from './bunnyMark';
import type { TextureMode } from './bunnyMark';

interface HudButtonProps {
  label: string;
  width: number;
  backgroundColor: string;
  hoverColor: string;
  borderColor?: string;
  textColor?: string;
  disabled?: boolean;
  onClick: () => void;
}

function HudButton({
  label,
  width,
  backgroundColor,
  hoverColor,
  borderColor,
  textColor = '#E2E8F0',
  disabled = false,
  onClick,
}: HudButtonProps) {
  const [hovered, setHovered] = useState(false);

  return (
    <rect
      width={width}
      height={28}
      borderRadius={6}
      borderWidth={borderColor ? 1 : 0}
      borderColor={borderColor}
      backgroundColor={disabled ? 'rgba(255, 255, 255, 0.04)' : hovered ? hoverColor : backgroundColor}
      interactive={!disabled}
      cursor={disabled ? 'default' : 'pointer'}
      onMouseEnter={() => setHovered(true)}
      onMouseLeave={() => setHovered(false)}
      onClick={onClick}
    >
      <hbox width={width} height={28} justifyContent="center" alignItems="center">
        <text
          text={label}
          fontSize={14}
          fontWeight={500}
          lineHeight={1}
          fillColor={disabled ? 'rgba(203, 213, 225, 0.32)' : textColor}
        />
      </hbox>
    </rect>
  );
}

const STEPS = [10, 100, 1000] as const;

function BunnyHud({ bunnyMark }: { bunnyMark: BunnyMark }) {
  const [count, setCount] = useState(bunnyMark.count);
  const [mode, setMode] = useState<TextureMode>(bunnyMark.textureMode);

  const handleToggleMode = () => {
    const next: TextureMode = mode === 'spritesheet' ? 'separate' : 'spritesheet';
    bunnyMark.setTextureMode(next);
    setMode(next);
  };

  const handleAdd = (amount: number) => {
    bunnyMark.addBunny(amount);
    setCount(bunnyMark.count);
  };

  const handleRemove = (amount: number) => {
    bunnyMark.removeBunny(amount);
    setCount(bunnyMark.count);
  };

  const isSheet = mode === 'spritesheet';

  return (
    <container label="bunnymark-hud" zIndex={100}>
      <rect
        x={12}
        y={12}
        backgroundColor="rgba(24, 28, 36, 0.78)"
        borderRadius={10}
        borderWidth={1}
        borderColor="rgba(255, 255, 255, 0.12)"
      >
        <hbox paddingX={10} paddingY={8} gap={6} alignItems="center">
          <HudButton
            label={isSheet ? '当前：单图合批' : '当前：独立素材'}
            width={142}
            backgroundColor={isSheet ? 'rgba(100, 134, 166, 0.34)' : 'rgba(168, 132, 112, 0.34)'}
            hoverColor={isSheet ? 'rgba(118, 152, 184, 0.46)' : 'rgba(186, 148, 128, 0.46)'}
            borderColor={isSheet ? 'rgba(165, 194, 220, 0.32)' : 'rgba(218, 186, 168, 0.32)'}
            textColor={isSheet ? '#E6EEF5' : '#F4EAE4'}
            onClick={handleToggleMode}
          />
          <rect width={1} height={18} backgroundColor="rgba(255, 255, 255, 0.12)" />
          {STEPS.map((step) => (
            <HudButton
              key={`sub-${step}`}
              label={`-${step}`}
              width={step === 1000 ? 60 : step === 100 ? 52 : 44}
              backgroundColor="rgba(255, 255, 255, 0.08)"
              hoverColor="rgba(255, 255, 255, 0.16)"
              textColor="#CBD5E1"
              disabled={count === 0}
              onClick={() => handleRemove(step)}
            />
          ))}
          <rect width={114} height={28} borderRadius={6} backgroundColor="rgba(15, 18, 24, 0.42)">
            <hbox width={114} height={28} justifyContent="center" alignItems="center">
              <text text={`数量：${count}`} fontSize={14} fontWeight={500} lineHeight={1} fillColor="#E2E8F0" />
            </hbox>
          </rect>
          {STEPS.map((step) => (
            <HudButton
              key={`add-${step}`}
              label={`+${step}`}
              width={step === 1000 ? 60 : step === 100 ? 52 : 44}
              backgroundColor="rgba(116, 158, 140, 0.24)"
              hoverColor="rgba(132, 176, 158, 0.36)"
              textColor="#DCECE5"
              onClick={() => handleAdd(step)}
            />
          ))}
        </hbox>
      </rect>
    </container>
  );
}

export function mountHud(bunnyMark: BunnyMark) {
  createRoot().render(<BunnyHud bunnyMark={bunnyMark} />);
}
