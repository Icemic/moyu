import { moyu } from '@momoyu-ink/kit';
import Bunny, { type Bounds, type SpawnSide } from './bunny';

export type TextureMode = 'spritesheet' | 'separate';

export const SPRITESHEET_SRC = 'bunny/bunnies_sheet.png';

export const STANDALONE_TEXTURES = [
  'bunny/rabbitv3_ash.png',
  'bunny/rabbitv3_batman.png',
  'bunny/rabbitv3_bb8.png',
  'bunny/rabbitv3_frankenstein.png',
  'bunny/rabbitv3_neo.png',
  'bunny/rabbitv3_sonic.png',
  'bunny/rabbitv3_spidey.png',
  'bunny/rabbitv3_stormtrooper.png',
  'bunny/rabbitv3_superman.png',
  'bunny/rabbitv3_tron.png',
  'bunny/rabbitv3_wolverine.png',
  'bunny/rabbitv3.png',
] as const;

const SHEET_W = 128;
const SHEET_H = 128;
const CELL_W = 32;
const CELL_H = 40;
const PAD_X = 3;
const PAD_Y = 4;
const SPRITE_W = 25;
const SPRITE_H = 32;
const SHEET_COLS = 4;

// Normalized [x0, y0, x1, y1] regions matching STANDALONE_TEXTURES order inside bunnies_sheet.png.
export const SPRITESHEET_AREAS: readonly [number, number, number, number][] = STANDALONE_TEXTURES.map((_, index) => {
  const col = index % SHEET_COLS;
  const row = Math.floor(index / SHEET_COLS);
  const x0 = col * CELL_W + PAD_X;
  const y0 = row * CELL_H + PAD_Y;
  return [x0 / SHEET_W, y0 / SHEET_H, (x0 + SPRITE_W) / SHEET_W, (y0 + SPRITE_H) / SHEET_H];
});

const FULL_AREA: [number, number, number, number] = [0, 0, 1, 1];
const XY_MASK = moyu.TransformMask.X | moyu.TransformMask.Y;

export default class BunnyMark {
  public bunnies: Bunny[] = [];
  public bounds: Bounds;
  public textureMode: TextureMode;
  public readonly containerId: number;
  public lastTime = Date.now();
  private spawnSeq = 0;
  private idsBuf = new Uint32Array(0);
  private xyBuf = new Float32Array(0);

  public constructor(bounds: Bounds, initialMode: TextureMode = 'spritesheet') {
    this.bounds = bounds;
    this.textureMode = initialMode;
    this.containerId = moyu.createInstance('container', 'bunny-layer', { zIndex: 0 });
    moyu.addChild(0, this.containerId);
  }

  public get count(): number {
    return this.bunnies.length;
  }

  private ensureBufferCapacity(required: number) {
    if (required <= this.idsBuf.length) {
      return;
    }
    let nextCap = this.idsBuf.length === 0 ? 1024 : this.idsBuf.length;
    while (nextCap < required) {
      nextCap *= 2;
    }
    const nextIds = new Uint32Array(nextCap);
    nextIds.set(this.idsBuf);
    this.idsBuf = nextIds;

    const nextXy = new Float32Array(nextCap * 2);
    nextXy.set(this.xyBuf);
    this.xyBuf = nextXy;
  }

  public addBunny(num: number) {
    this.ensureBufferCapacity(this.bunnies.length + num);
    for (let i = 0; i < num; i++) {
      const variantIndex = this.spawnSeq % STANDALONE_TEXTURES.length;
      const spawnSide: SpawnSide = this.spawnSeq % 2 === 0 ? 'left' : 'right';
      const initialX = spawnSide === 'left' ? this.bounds.left : this.bounds.right;
      const initialY = this.bounds.top + Math.random() * 140;

      const props =
        this.textureMode === 'spritesheet'
          ? {
              src: SPRITESHEET_SRC,
              area: SPRITESHEET_AREAS[variantIndex],
              pivot: [0.5, 1.0],
              x: initialX,
              y: initialY,
            }
          : {
              src: STANDALONE_TEXTURES[variantIndex],
              pivot: [0.5, 1.0],
              x: initialX,
              y: initialY,
            };

      const id = moyu.createInstance('sprite', '', props);
      const bunny = new Bunny(id, variantIndex, this.bounds, spawnSide);
      bunny.position.x = initialX;
      bunny.position.y = initialY;
      this.idsBuf[this.bunnies.length] = id;
      this.bunnies.push(bunny);

      moyu.addChild(this.containerId, id);
      this.spawnSeq++;
    }
  }

  public removeBunny(num: number) {
    const removeCount = Math.min(num, this.bunnies.length);
    for (let i = 0; i < removeCount; i++) {
      const bunny = this.bunnies.pop();
      if (bunny) {
        bunny.destroy(this.containerId);
      }
    }
  }

  public setTextureMode(mode: TextureMode) {
    if (mode === this.textureMode) {
      return;
    }
    this.textureMode = mode;

    const entries: Array<number | Record<string, any>> = new Array(this.bunnies.length * 2);
    for (let i = 0; i < this.bunnies.length; i++) {
      const bunny = this.bunnies[i];
      entries[i * 2] = bunny.id;
      entries[i * 2 + 1] =
        mode === 'spritesheet'
          ? {
              src: SPRITESHEET_SRC,
              area: SPRITESHEET_AREAS[bunny.variantIndex],
            }
          : {
              src: STANDALONE_TEXTURES[bunny.variantIndex],
              area: FULL_AREA,
            };
    }
    moyu.updatePropsBatch(entries);
  }

  public update() {
    const time = Date.now();
    const deltaFrame = Math.min(((time - this.lastTime) / 1000) * 60, 4);
    const n = this.bunnies.length;
    for (let i = 0; i < n; i++) {
      const bunny = this.bunnies[i];
      bunny.update(deltaFrame);
      this.xyBuf[i * 2] = bunny.position.x;
      this.xyBuf[i * 2 + 1] = bunny.position.y;
    }
    if (n > 0) {
      moyu.updateTransformsBatch(this.idsBuf.subarray(0, n), this.xyBuf.subarray(0, n * 2), XY_MASK);
    }
    this.lastTime = time;
  }
}
