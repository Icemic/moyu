import { moyu } from '@momoyu-ink/kit';

export interface Bounds {
  left: number;
  right: number;
  top: number;
  bottom: number;
}

export type SpawnSide = 'left' | 'right';

export default class Bunny {
  public id: number;
  public variantIndex: number;
  public gravity: number;
  public speedX: number;
  public speedY: number;
  public position = {
    x: 0,
    y: 0,
  };
  public bounds: Bounds;

  public constructor(id: number, variantIndex: number, bounds: Bounds, spawnSide: SpawnSide) {
    this.id = id;
    this.variantIndex = variantIndex;
    this.gravity = 0.75;
    this.bounds = bounds;

    // Spawn from the upper left or right edge and launch inward like Pixi's BunnyMark.
    this.position.x = spawnSide === 'left' ? bounds.left : bounds.right;
    this.position.y = bounds.top + Math.random() * 140;

    const vx = 2 + Math.random() * 10;
    this.speedX = spawnSide === 'left' ? vx : -vx;
    this.speedY = Math.random() * 10 - 6;
  }

  public update(deltaFrame: number) {
    this.position.x += this.speedX * deltaFrame;
    this.position.y += this.speedY * deltaFrame;
    this.speedY += this.gravity * deltaFrame;

    if (this.position.x > this.bounds.right) {
      this.speedX *= -1;
      this.position.x = this.bounds.right;
    } else if (this.position.x < this.bounds.left) {
      this.speedX *= -1;
      this.position.x = this.bounds.left;
    }

    if (this.position.y > this.bounds.bottom) {
      this.speedY *= -0.85;
      this.position.y = this.bounds.bottom;
      if (Math.random() > 0.5) {
        this.speedY -= Math.random() * 6;
      }
    } else if (this.position.y < this.bounds.top) {
      this.speedY = 0;
      this.position.y = this.bounds.top;
    }
  }

  public destroy(containerId: number) {
    moyu.removeChild(containerId, this.id);
    moyu.destroyInstance(this.id);
  }
}
