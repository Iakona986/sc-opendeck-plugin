// A headless Property Inspector for the colour control on the trigger's Colour row.
//
// Loads the real pi.js into the stub DOM from dom.js and drives the control as the Stream Deck app
// does. The stub does not bubble events, so the generic readers skipping `[data-colour]` is
// checked by tests/pi_colour.rs reading pi.js, not here. Run by tests/pi_colour.rs.

'use strict';

const fs = require('fs');
const path = require('path');
const vm = require('vm');
const assert = require('assert');
const { Element, element } = require('./dom.js');

const dir = process.argv[2];
if (!dir) {
  throw new Error('usage: node colour.js <propertyinspector dir>');
}

const TRIGGER = 'org.sc-opendeck.plugin.trigger';

function buildDocument() {
  const root = new Element('#document');
  const section = element('section', null, { 'data-action': TRIGGER });
  const group = element('details');
  const row = element('div', null, { class: 'row' });
  row.appendChild(element('label', null, {})).textContent = 'Colour';
  group.appendChild(row);
  row.appendChild(
    element('span', 'icon-colour', {
      'data-colour': '',
      'data-setting': 'icon_color',
      'data-default': 'role:accent',
      'data-role-setting': 'icon_role',
    })
  );
  group.appendChild(
    element('span', 'label-colour', {
      'data-colour': '',
      'data-setting': 'label_color',
      'data-default': 'role:label',
    })
  );
  group.appendChild(
    element('span', 'on-colour', {
      'data-colour': '',
      'data-setting': 'on_color',
      'data-default': 'role:accent',
      'data-default-switch': 'role:ready',
    })
  );
  group.appendChild(element('button', 'reset-colours', { 'data-reset-colours': '' }));
  section.appendChild(group);
  root.appendChild(section);

  root.appendChild(
    element('span', 'global-colour', {
      'data-colour': '',
      'data-global': 'key_intro_color',
      'data-default': 'role:accent',
    })
  );
  root.appendChild(element('input', 'global-theme-mode', { 'data-global': 'theme_mode' }));
  root.appendChild(element('div', 'status-bar'));
  root.getElementById = (id) => root.querySelector('#' + id);
  root.createElement = (tag) => new Element(tag);
  return root;
}

function open(settings, globals) {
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
  vm.runInContext(
    'globalThis.window = globalThis; window.SC_FIELDS = []; window.SC_ACTIONS = null;',
    context,
    { filename: 'harness' }
  );
  vm.runInContext(fs.readFileSync(path.join(dir, 'pi.js'), 'utf8'), context, { filename: 'pi.js' });
  context.connectElgatoStreamDeckSocket(
    28196,
    'PI-UUID',
    'registerPropertyInspector',
    JSON.stringify({ devices: [] }),
    JSON.stringify({ action: TRIGGER, payload: { settings } })
  );
  socket.onopen();
  const receive = (value) =>
    socket.onmessage({
      data: JSON.stringify({ event: 'didReceiveGlobalSettings', payload: { settings: value } }),
    });
  if (globals !== null) {
    receive(globals || {});
  }

  const parts = (id) => document.getElementById(id).colourParts;
  return {
    receive,
    icon: () => parts('icon-colour'),
    label: () => parts('label-colour'),
    on: () => parts('on-colour'),
    global: () => parts('global-colour'),
    savedGlobals() {
      const last = sent.filter((message) => message.event === 'setGlobalSettings').pop();
      assert.ok(last, 'nothing was saved');
      return last.payload;
    },
    reset: () => document.getElementById('reset-colours').dispatch('click'),
    choose(which, value) {
      const select = which.select;
      select.value = value;
      select.dispatch('change');
    },
    theme(value) {
      const input = document.getElementById('global-theme-mode');
      input.value = value;
      input.dispatch('change');
    },
    pick(which, value) {
      which.picker.value = value;
      which.picker.dispatch('change');
    },
    labels: (which) => which.select.options.map((item) => item.textContent),
    saved() {
      const last = sent.filter((message) => message.event === 'setSettings').pop();
      assert.ok(last, 'nothing was saved');
      return last.payload;
    },
  };
}

const tests = {
  default_clears_the_setting() {
    const pi = open({ icon_color: 'role:danger' });
    assert.strictEqual(pi.icon().select.value, 'role:danger');
    pi.choose(pi.icon(), '');
    assert.ok(!('icon_color' in pi.saved()));
    assert.strictEqual(pi.icon().select.value, '');
  },

  the_select_is_named_by_its_row_label() {
    const pi = open({});
    assert.strictEqual(pi.icon().select.attributes['aria-label'], 'Colour');
  },

  default_names_the_page_role() {
    const pi = open({ icon_role: 'mode' });
    assert.strictEqual(pi.labels(pi.icon())[0], 'Default (Mode)');
    assert.strictEqual(pi.icon().swatch.style.background, '#9b7cf2');
    const plain = open({});
    assert.strictEqual(plain.labels(plain.icon())[0], 'Default (Accent)');
    assert.strictEqual(plain.labels(plain.label())[0], 'Default (Label)');
    assert.strictEqual(plain.label().swatch.style.background, '#8fb3d9');
  },

  danger_role_names_the_default() {
    const pi = open({ icon_role: 'danger' });
    assert.strictEqual(pi.labels(pi.icon())[0], 'Default (Danger)');
    assert.strictEqual(pi.icon().swatch.style.background, '#ff4136');
    pi.choose(pi.icon(), 'custom');
    assert.strictEqual(pi.saved().icon_color, '#ff4136');
  },

  three_digit_hex_opens_as_custom() {
    const pi = open({ icon_color: '#f80' });
    assert.strictEqual(pi.icon().select.value, 'custom');
    assert.strictEqual(pi.icon().picker.value, '#ff8800');
    assert.strictEqual(pi.icon().swatch.style.background, '#ff8800');
    const themed = open({ icon_color: 'role:mode' }, { theme_mode: '#0f0' });
    assert.strictEqual(themed.icon().swatch.style.background, '#00ff00');
  },

  a_role_stores_its_name() {
    const pi = open({});
    pi.choose(pi.icon(), 'role:mode');
    assert.strictEqual(pi.saved().icon_color, 'role:mode');
    assert.strictEqual(pi.icon().picker.hidden, true);
  },

  a_change_bubbling_from_the_select_saves_only_the_role() {
    const pi = open({ icon_role: 'mode' });
    pi.choose(pi.icon(), 'role:mode');
    assert.deepStrictEqual(pi.saved(), { icon_role: 'mode', icon_color: 'role:mode' });
  },

  an_unknown_role_shows_default() {
    const pi = open({ icon_color: 'role:bogus' });
    assert.strictEqual(pi.icon().select.value, '');
  },

  a_global_control_waits_for_the_globals() {
    const pi = open({}, null);
    const control = pi.global();
    assert.strictEqual(control.select.disabled, true);
    assert.strictEqual(control.picker.disabled, true);
    pi.receive({});
    assert.strictEqual(control.select.disabled, false);
    pi.choose(control, 'role:charge');
    assert.deepStrictEqual(pi.savedGlobals(), { key_intro_color: 'role:charge' });
  },

  a_switch_toggle_defaults_on_to_ready() {
    const plain = open({});
    assert.strictEqual(plain.labels(plain.on())[0], 'Default (Accent)');
    assert.strictEqual(plain.on().swatch.style.background, '#3d9df2');
    const switched = open({ toggle_style: 'switch' });
    assert.strictEqual(switched.labels(switched.on())[0], 'Default (Ready)');
    assert.strictEqual(switched.on().swatch.style.background, '#4cd96a');
  },

  custom_stores_hex_and_shows_the_picker() {
    const pi = open({});
    pi.choose(pi.icon(), 'custom');
    assert.strictEqual(pi.icon().picker.hidden, false);
    assert.strictEqual(pi.labels(pi.icon()).pop(), 'Custom');
    assert.strictEqual(pi.saved().icon_color, '#3d9df2');
    pi.pick(pi.icon(), '#ff8800');
    assert.strictEqual(pi.saved().icon_color, '#ff8800');
    assert.strictEqual(pi.icon().picker.hidden, false);
    assert.strictEqual(pi.icon().swatch.style.background, '#ff8800');
  },

  a_stored_hex_opens_as_custom() {
    const pi = open({ icon_color: '#123456' });
    assert.strictEqual(pi.icon().select.value, 'custom');
    assert.strictEqual(pi.icon().picker.value, '#123456');
    assert.strictEqual(pi.icon().picker.hidden, false);
  },

  the_swatch_follows_the_theme() {
    const pi = open({ icon_color: 'role:mode' }, { theme_mode: '#ff0000' });
    assert.strictEqual(pi.icon().swatch.style.background, '#ff0000');
    pi.receive({ theme_mode: '#00ff00' });
    assert.strictEqual(pi.icon().swatch.style.background, '#00ff00');
    pi.theme('#0000ff');
    assert.strictEqual(pi.icon().swatch.style.background, '#0000ff');
  },

  reset_colours_clears_the_group_but_keeps_icon_role() {
    const pi = open({ icon_color: 'role:danger', label_color: '#123456', icon_role: 'mode', border: 'thin' });
    pi.reset();
    assert.deepStrictEqual(pi.saved(), { icon_role: 'mode', border: 'thin' });
    assert.strictEqual(pi.icon().select.value, '');
    assert.strictEqual(pi.label().select.value, '');
  },
};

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
