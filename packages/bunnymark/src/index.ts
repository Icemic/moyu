import { addEventListener, executePluginCommand } from '@momoyu-ink/kit';
import BunnyMark from './bunnyMark';
import { mountHud } from './hud';

// Bunny coordinates use the bottom center of its 25x32 sprite.
const bunnyMark = new BunnyMark(
  {
    left: 12,
    right: 1280 - 12,
    top: 32,
    bottom: 720,
  },
  'spritesheet',
);

bunnyMark.addBunny(8000);
mountHud(bunnyMark);

let frame_count = 0;
let last_fps_time = 0;

const loop: FrameRequestCallback = (now) => {
  bunnyMark.update();

  frame_count++;

  if (now - last_fps_time > 1000) {
    console.log('fps(script):', frame_count);
    frame_count = 0;
    last_fps_time = now;
  }

  requestAnimationFrame(loop);
};

requestAnimationFrame(loop);

addEventListener('beforeunload', () => {
  executePluginCommand('system', {
    subCommand: 'quit',
  });
});
