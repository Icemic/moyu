// The demo project: a minimal visual novel screen built straight from the engine's
// JavaScript API. It draws a background, a card standing in for a character, a text box
// and one line of dialogue; a click advances the dialogue and logs the new line, which is
// how a host can see that input reached the engine.
//
// `moyu.pushCommand(name, args, callback?)` is the engine's node API: it returns the new
// node's id for `create_instance` and runs the callback for commands the engine answers
// asynchronously. The root node is always id 0.

const WIDTH = 1280;
const HEIGHT = 720;
const WHITE = 'ui/white.png';
const TILE = 64; // the white image is 64x64, so sprites scale by the size they cover

const LINES = [
  'Moyu is running inside Godot.',
  'The engine renders into a texture on Godot\'s device.',
  'Click to advance this line.',
  'The cube in front of the picture is drawn by Godot\'s own renderer.',
  'One more click to end the run.',
];

let index = 0;
let line_node = 0;

/** Create a node and add it to the stage. */
function add(type, name, props) {
  const id = moyu.pushCommand('create_instance', [type, name, props]);
  moyu.pushCommand('add_child', [0, id]);
  return id;
}

/** A sprite that covers a rectangle of the stage, in the given colour. */
function fill(name, x, y, width, height, tint) {
  return add('sprite', name, {
    src: WHITE,
    tint: tint,
    x: x,
    y: y,
    scaleX: width / TILE,
    scaleY: height / TILE,
  });
}

fill('background', 0, 0, WIDTH, HEIGHT, '#22304aff');
fill('card', 420, 70, 440, 330, '#e7931cff');
fill('textbox', 80, 470, 1120, 200, '#000000c0');

// A clickable area that asks for the pointer cursor: the host has to keep that choice on
// screen even though Godot sets the cursor shape itself for its own controls.
add('sprite', 'link', {
  src: WHITE,
  tint: '#3a5bffff',
  x: 980,
  y: 90,
  scaleX: 220 / TILE,
  scaleY: 90 / TILE,
  interactive: true,
  cursor: 'pointer',
});

line_node = add('text', 'line', {
  text: LINES[0],
  x: 120,
  y: 505,
  boxWidth: 1040,
  fontSize: 34,
  lineHeight: 1.4,
  fillColor: '#ffffffff',
});

/** Show the next line; the click that runs past the last one asks the host to quit. */
function advance() {
  index += 1;
  if (index >= LINES.length) {
    console.log('[demo] past the last line, asking the host to quit');
    moyu.executePluginCommand('system', { subCommand: 'quit' });
    return;
  }

  moyu.pushCommand('update_props', [line_node, { text: LINES[index] }]);
  console.log('[demo] click -> line ' + index + ': ' + LINES[index]);
}

// The engine delivers input to this global as it happens; the demo only needs clicks.
globalThis.__moyu_receive_event = (event) => {
  if (event.name === 'beforeunload') {
    // Closing the window reaches the project before the window goes away, which is what
    // a confirmation dialog or a save hook needs. This demo just records that it arrived.
    console.log('[demo] beforeunload reached the project; staying open');
    return;
  }

  if (event.name !== 'mouseevent' || event.body.kind !== 'Click') {
    return;
  }
  advance();
};

// Writing a permanent variable makes the engine save its global data, which is how the
// demo shows where engine data lands: the host points that directory at Godot's user://.
moyu.executePluginCommand('scenario', {
  subCommand: 'setPermanentVariable',
  key: 'demo_started',
  value: true,
});

console.log('[demo] project loaded with ' + LINES.length + ' lines');
