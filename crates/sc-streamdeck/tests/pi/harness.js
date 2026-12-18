// A headless Property Inspector, for the half that lives in JavaScript.
//
// `pi.js` decides which action list wins and whether a binding survives being looked at. Neither
// decision is observable from Rust — the plugin sends the same message either way — so this loads
// the real `fields.js`, `actions.js` and `pi.js` into a stub DOM and drives them the way the
// Stream Deck app does. Run by `tests/pi_picker.rs`; `node tests/pi/harness.js <dir>` also works.
//
// The DOM stub models only what `pi.js` touches. `pi_picker.rs` asserts that the element ids it
// hard-codes still exist in `pi.html`, which is the join that would otherwise rot silently.

'use strict';

const fs = require('fs');
const path = require('path');
const vm = require('vm');
const assert = require('assert');

const dir = process.argv[2];
if (!dir) {
  throw new Error('usage: node harness.js <propertyinspector dir>');
}

const TRIGGER = 'org.sc-opendeck.plugin.trigger';

// ---------------------------------------------------------------------------------------------
// A DOM, to the depth pi.js reaches
// ---------------------------------------------------------------------------------------------

const { Element, element } = require('./dom.js');

/// The subset of pi.html the trigger panel needs, plus the shared drift block.
function buildDocument() {
  const root = new Element('#document');

  const trigger = element('section', null, { 'data-action': TRIGGER });
  const select = element('select', 'trigger-action', { 'data-setting': 'action_name' });
  const hint = element('p', 'trigger-action-hint');
  const hold = element('input', 'trigger-hold', { 'data-setting': 'hold_to_confirm' });
  hold.type = 'checkbox';
  trigger.appendChild(select);
  trigger.appendChild(hint);
  trigger.appendChild(hold);
  root.appendChild(trigger);

  // A second section, so `showSection` has something to hide.
  root.appendChild(element('section', null, { 'data-action': 'org.sc-opendeck.plugin.status' }));

  const drift = element('div', 'drift');
  drift.hidden = true;
  drift.appendChild(element('p', 'drift-missing'));
  drift.appendChild(element('p', 'drift-unknown'));
  root.appendChild(drift);

  root.appendChild(element('div', 'status-bar'));

  root.getElementById = (id) => root.querySelector('#' + id);
  root.createElement = (tag) => new Element(tag);
  return root;
}

// ---------------------------------------------------------------------------------------------
// Loading the real scripts
// ---------------------------------------------------------------------------------------------

/// A fresh Property Inspector, connected and registered, for one action with `settings`.
///
/// `pi.js` holds its socket in a top-level `let`, which in a classic script is a binding in the
/// global declarative record rather than a property of the global object — invisible from out
/// here. The stub keeps its own reference instead, which is what the events below are fired on.
function open(settings) {
  const document = buildDocument();
  const sent = [];
  let socket = null;

  class WebSocket {
    constructor() {
      this.readyState = WebSocket.OPEN;
      socket = this;
    }
    send(text) {
      sent.push(JSON.parse(text));
    }
  }
  WebSocket.OPEN = 1;

  const context = vm.createContext({ document, WebSocket, console });
  // `fields.js` and `actions.js` assign to `window`, and `pi.js` reads back from it.
  vm.runInContext('globalThis.window = globalThis;', context, { filename: 'harness' });
  for (const file of ['fields.js', 'actions.js', 'pi.js']) {
    const source = fs.readFileSync(path.join(dir, file), 'utf8');
    vm.runInContext(source, context, { filename: file });
  }

  const actionInfo = JSON.stringify({ action: TRIGGER, payload: { settings } });
  context.connectElgatoStreamDeckSocket(
    28196,
    'PI-UUID',
    'registerPropertyInspector',
    '{}',
    actionInfo
  );
  socket.onopen();

  return {
    document,
    sent,
    // Copied out of the vm realm: `deepStrictEqual` compares prototypes, and an array built
    // inside the context is not an outer-realm `Array` however equal its contents are.
    bundled: () => Array.from(context.SC_ACTIONS),
    picker: () => document.getElementById('trigger-action'),
    hint: () => document.getElementById('trigger-action-hint').textContent,
    names: () => document.getElementById('trigger-action').options.map((option) => option.value),
    deliver(payload) {
      socket.onmessage({
        data: JSON.stringify({ event: 'sendToPropertyInspector', payload }),
      });
    },
    settingsChanged(settings) {
      socket.onmessage({
        data: JSON.stringify({ event: 'didReceiveSettings', payload: { settings } }),
      });
    },
  };
}

const live = (actions, drift) => ({
  source: 'live',
  actions,
  drift: drift || { unknown_to_plugin: [], missing_from_game: [] },
});

const LIVE_THREE = [
  { name: 'v_lights', category: 'lights_controller' },
  { name: 'v_eject', category: 'seat_general' },
  { name: 'v_toggle_quantum_mode', category: 'spaceship_quantum' },
];

// ---------------------------------------------------------------------------------------------
// The properties
// ---------------------------------------------------------------------------------------------

const tests = {
  'the picker populates from the bundled list with the game closed'() {
    const pi = open({ action_name: 'v_lights' });
    const bundled = pi.bundled();

    assert.ok(bundled.length > 0, 'actions.js should carry the generated snapshot');
    assert.deepStrictEqual(
      pi.names(),
      bundled.map((action) => action.name).sort(compareByCategoryThenName(bundled)),
      'every bundled action is offered, grouped by category'
    );
    assert.match(
      pi.hint(),
      /bundled list/,
      'the fallback must say it is a fallback: ' + pi.hint()
    );
    assert.strictEqual(pi.picker().value, 'v_lights', 'the binding is selected');
  },

  'the live list supersedes the bundled one'() {
    const pi = open({ action_name: 'v_lights' });
    assert.strictEqual(
      pi.names().length,
      pi.bundled().length,
      'the picker starts on the whole bundled list'
    );

    pi.deliver(live(LIVE_THREE));

    // Grouped by category, categories sorted: lights_controller, seat_general, spaceship_quantum.
    assert.deepStrictEqual(pi.names(), ['v_lights', 'v_eject', 'v_toggle_quantum_mode']);
    assert.match(pi.hint(), /3 actions from the running game\./, pi.hint());
    assert.doesNotMatch(pi.hint(), /bundled/, 'the live list is not a fallback: ' + pi.hint());
    assert.strictEqual(pi.picker().value, 'v_lights', 'the binding survives the swap');
  },

  'losing the game falls back rather than keeping a stale list'() {
    const pi = open({ action_name: 'v_lights' });
    pi.deliver(live(LIVE_THREE));
    assert.strictEqual(pi.names().length, 3);

    pi.deliver({ source: 'none', actions: null, drift: null });

    assert.strictEqual(pi.names().length, pi.bundled().length, 'back to the bundled snapshot');
    assert.match(pi.hint(), /bundled list/, pi.hint());
  },

  'a binding the live list does not contain is preserved, not cleared'() {
    // The dangerous case: a key configured against a different game version. Opening the inspector
    // must not be what unbinds it.
    const pi = open({ action_name: 'v_mining_mode' });
    pi.deliver(live(LIVE_THREE));

    assert.ok(
      pi.names().includes('v_mining_mode'),
      'the binding was dropped from the picker: ' + pi.names().join(', ')
    );
    assert.strictEqual(pi.picker().value, 'v_mining_mode', 'and is still the selected value');
    assert.match(pi.hint(), /v_mining_mode/, 'the hint explains the unfamiliar entry: ' + pi.hint());

    // The failure this guards against is not visual. Touching any other control saves the whole
    // settings object, so a blanked picker would write the blank back over the binding.
    pi.document.getElementById('trigger-hold').dispatch('change');
    const saved = pi.sent.filter((message) => message.event === 'setSettings').pop();
    assert.ok(saved, 'the change should have saved');
    assert.strictEqual(
      saved.payload.action_name,
      'v_mining_mode',
      'saving another field unbound the key: ' + JSON.stringify(saved.payload)
    );
  },

  'a binding that arrives after the list is preserved as well'() {
    // `didReceiveSettings` can carry a binding the picker was not built for — the plugin writing
    // settings, or the app restoring them. Reapplying without rebuilding would blank the select.
    const pi = open({ action_name: 'v_lights' });
    pi.deliver(live(LIVE_THREE));

    pi.settingsChanged({ action_name: 'v_mining_mode' });

    assert.ok(pi.names().includes('v_mining_mode'), pi.names().join(', '));
    assert.strictEqual(pi.picker().value, 'v_mining_mode');
  },

  'a binding the bundled list does not contain is preserved too'() {
    const pi = open({ action_name: 'v_mining_mode' });
    assert.ok(pi.names().includes('v_mining_mode'), pi.names().join(', '));
    assert.strictEqual(pi.picker().value, 'v_mining_mode');
  },

  'drift is shown, with the two directions kept apart'() {
    const pi = open({ action_name: 'v_lights' });
    pi.deliver(
      live(LIVE_THREE, {
        unknown_to_plugin: ['v_toggle_quantum_mode'],
        missing_from_game: ['mobiglas', 'v_flightready'],
      })
    );

    const block = pi.document.getElementById('drift');
    const missing = pi.document.getElementById('drift-missing');
    const unknown = pi.document.getElementById('drift-unknown');

    assert.strictEqual(block.hidden, false, 'the drift block should be shown');
    assert.strictEqual(missing.hidden, false);
    assert.match(missing.textContent, /mobiglas, v_flightready/, missing.textContent);
    assert.match(missing.textContent, /nothing when pressed/, missing.textContent);
    assert.strictEqual(unknown.hidden, false);
    assert.match(unknown.textContent, /^The game offers 1 action/, unknown.textContent);
  },

  'a matching allowlist shows no drift block at all'() {
    const pi = open({ action_name: 'v_lights' });
    pi.deliver(live(LIVE_THREE));
    assert.strictEqual(pi.document.getElementById('drift').hidden, true);
  },

  'an unrecognised message is ignored rather than clearing the picker'() {
    const pi = open({ action_name: 'v_lights' });
    pi.deliver({ someOtherThing: true });
    assert.strictEqual(pi.names().length, pi.bundled().length, 'the bundled list is still there');
  },
};

/// The bundled list is grouped by category and the categories are sorted, so the expected order of
/// `select.options` is not `SC_ACTIONS` order. Rebuilds it the way `populateActionPicker` does.
function compareByCategoryThenName(actions) {
  const order = new Map();
  const categories = [...new Set(actions.map((action) => action.category))].sort((a, b) =>
    a.localeCompare(b)
  );
  let index = 0;
  for (const category of categories) {
    const members = actions.filter((entry) => entry.category === category);
    for (const action of members.sort((x, y) => x.name.localeCompare(y.name))) {
      order.set(action.name, index++);
    }
  }
  return (a, b) => order.get(a) - order.get(b);
}

let failures = 0;
for (const [name, run] of Object.entries(tests)) {
  try {
    run();
    console.log('ok   ' + name);
  } catch (error) {
    failures += 1;
    console.log('FAIL ' + name);
    console.log('     ' + (error && error.message ? error.message : error));
  }
}
console.log(Object.keys(tests).length - failures + ' passed, ' + failures + ' failed');
process.exit(failures === 0 ? 0 : 1);
