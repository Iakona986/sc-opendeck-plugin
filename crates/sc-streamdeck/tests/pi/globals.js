// A headless Property Inspector for the plugin-wide Profiles panel: page rows, delays, Decks, Reset.
//
// Loads the real pi.js into the stub DOM from dom.js, builds the panel's controls the way pi.html
// declares them, and drives them as the Stream Deck app does. Run by tests/pi_globals.rs, which
// also checks that every control built here exists in pi.html with the same attributes.

'use strict';

const fs = require('fs');
const path = require('path');
const vm = require('vm');
const assert = require('assert');
const { Element, element } = require('./dom.js');

const dir = process.argv[2];
if (!dir) {
  throw new Error('usage: node globals.js <propertyinspector dir>');
}

const TRIGGER = 'org.sc-opendeck.plugin.trigger';
const PAGES = ['Flight', 'Ship', 'Ship Weapons', 'Ship IFCS', 'On Foot', 'Social', 'Mining', 'Salvage', 'Scanning'];

// [id, setting, "Same as" label or '', default], as pi.html declares each page row.
const PAGE_ROWS = [
  ['global-flight-page', 'profile_flight_page', '', 'Flight'],
  ['global-space-page', 'profile_space_page', 'Same as pilot seat', 'same'],
  ['global-crew-page', 'profile_crew_page', 'Same as pilot seat', 'Ship'],
  ['global-gunner-page', 'profile_gunner_page', 'Same as crew seat', 'Ship Weapons'],
  ['global-on-foot-page', 'profile_on_foot_page', '', 'On Foot'],
  ['global-eva-page', 'profile_eva_page', 'Same as on foot', 'same'],
  ['global-mining-page', 'profile_mining_page', '', 'Mining'],
  ['global-salvage-page', 'profile_salvage_page', '', 'Salvage'],
  ['global-scanning-page', 'profile_scanning_page', '', 'Scanning'],
];

// What Reset must write: the plugin's defaults, spelled out independently of pi.js.
const DEFAULTS = {
  auto_profile_switch: true,
  profile_flight_page: 'Flight',
  profile_space_page: 'same',
  profile_crew_page: 'Ship',
  profile_gunner_page: 'Ship Weapons',
  profile_on_foot_page: 'On Foot',
  profile_eva_page: 'same',
  profile_mining_page: 'Mining',
  profile_salvage_page: 'Salvage',
  profile_scanning_page: 'Scanning',
  profile_submodes_from_crew: true,
  profile_switch_delay: 1,
  profile_altitude_delay: 3,
  profile_manual: 'stay',
  profile_manual_return: 30,
  profile_decks_off: [],
  profile_on_launch: true,
};

const THEME = {
  theme_accent: '#3d9df2',
  theme_mode: '#9b7cf2',
  theme_danger: '#ff4136',
  theme_caution: '#d9a441',
  theme_active: '#ffd01c',
  theme_ready: '#4cd96a',
  theme_charge: '#2fc4a8',
  theme_label: '#8fb3d9',
  theme_value: '#eaf4ff',
  theme_track: '#16263a',
  theme_face: '#0a1220',
  theme_absent: '#4f6378',
};

function optionOf(value) {
  const node = new Element('option');
  node.value = value;
  return node;
}

function selectOf(id, key, values, extra) {
  const node = element('select', id, Object.assign({ 'data-global': key }, extra || {}));
  for (const value of values) {
    node.appendChild(optionOf(value));
  }
  return node;
}

function numberOf(id, key, min, max, step) {
  const node = element('input', id, { 'data-global': key, 'data-type': 'number' });
  node.type = 'number';
  node.min = String(min);
  node.max = String(max);
  node.step = String(step);
  return node;
}

function buildDocument() {
  const root = new Element('#document');
  root.appendChild(element('section', null, { 'data-action': TRIGGER }));

  const panel = element('div', 'global-profiles');
  panel.appendChild(
    selectOf('global-auto-profile', 'auto_profile_switch', ['true', 'false'], { 'data-type': 'bool' })
  );
  for (const [id, key, same, fallback] of PAGE_ROWS) {
    panel.appendChild(
      element('select', id, { 'data-global': key, 'data-pages': same, 'data-default': fallback })
    );
  }
  panel.appendChild(
    selectOf('global-submodes-crew', 'profile_submodes_from_crew', ['true', 'false'], {
      'data-type': 'bool',
    })
  );
  panel.appendChild(numberOf('global-switch-delay', 'profile_switch_delay', 0, 5, 0.1));
  panel.appendChild(numberOf('global-altitude-delay', 'profile_altitude_delay', 0, 10, 0.1));
  panel.appendChild(selectOf('global-manual', 'profile_manual', ['stay', 'return', 'hold']));
  const returnRow = element('div', 'global-manual-return-row', {
    'data-global-show-when': 'profile_manual=return',
  });
  returnRow.appendChild(numberOf('global-manual-return', 'profile_manual_return', 5, 600, 1));
  panel.appendChild(returnRow);
  panel.appendChild(
    element('div', 'global-decks', { 'data-global': 'profile_decks_off', 'data-type': 'decks' })
  );
  const launch = element('input', 'global-profile-on-launch', {
    'data-global': 'profile_on_launch',
    'data-type': 'bool',
    'data-default': 'true',
  });
  launch.type = 'checkbox';
  panel.appendChild(launch);
  const fromGame = element('input', 'global-passphrase-from-game', {
    'data-global': 'passphrase_from_game',
    'data-type': 'bool',
    'data-default': 'true',
  });
  fromGame.type = 'checkbox';
  panel.appendChild(fromGame);
  panel.appendChild(element('p', 'global-passphrase-source'));
  panel.appendChild(element('button', 'global-profiles-reset'));
  root.appendChild(panel);

  const theme = element('div', 'global-theme');
  for (const [key, color] of Object.entries(THEME)) {
    const input = element('input', 'global-' + key.replace('_', '-'), { 'data-global': key });
    input.type = 'color';
    input.value = color;
    theme.appendChild(input);
  }
  theme.appendChild(element('button', 'global-theme-reset'));
  root.appendChild(theme);

  root.appendChild(element('div', 'status-bar'));
  root.getElementById = (id) => root.querySelector('#' + id);
  root.createElement = (tag) => new Element(tag);
  return root;
}

/// A connected inspector that has received `globals`, with `devices` in its registration info.
function open(globals, devices) {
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
    JSON.stringify({ devices: devices || [] }),
    JSON.stringify({ action: TRIGGER, payload: { settings: {} } })
  );
  socket.onopen();
  socket.onmessage({
    data: JSON.stringify({ event: 'didReceiveGlobalSettings', payload: { settings: globals } }),
  });

  const get = (id) => document.getElementById(id);
  return {
    get,
    values: (id) => get(id).options.map((item) => item.value),
    labels: (id) => get(id).options.map((item) => item.textContent),
    change(id, value) {
      get(id).value = value;
      get(id).dispatch('change');
    },
    plugin(payload) {
      socket.onmessage({
        data: JSON.stringify({ event: 'sendToPropertyInspector', payload }),
      });
    },
    saves: () => sent.filter((message) => message.event === 'setGlobalSettings').length,
    saved() {
      const last = sent.filter((message) => message.event === 'setGlobalSettings').pop();
      assert.ok(last, 'nothing was saved');
      return last.payload;
    },
  };
}

const tests = {
  "every page row lists the shipped pages, its fallback and Don't switch"() {
    const pi = open({});
    assert.deepStrictEqual(pi.values('global-flight-page'), [...PAGES, 'none']);
    assert.deepStrictEqual(pi.values('global-space-page'), [...PAGES, 'same', 'none']);
    assert.deepStrictEqual(pi.labels('global-eva-page').slice(-2), ['Same as on foot', "Don't switch"]);
    assert.deepStrictEqual(pi.labels('global-crew-page').slice(-2), ['Same as pilot seat', "Don't switch"]);
  },

  'an absent or empty row shows its default and none shows Don\'t switch'() {
    const pi = open({ profile_crew_page: '', profile_mining_page: 'none' });
    assert.strictEqual(pi.get('global-flight-page').value, 'Flight');
    assert.strictEqual(pi.get('global-space-page').value, 'same');
    assert.strictEqual(pi.get('global-crew-page').value, 'Ship');
    assert.strictEqual(pi.get('global-gunner-page').value, 'Ship Weapons');
    assert.strictEqual(pi.get('global-mining-page').value, 'none');
  },

  "a page name of the player's own shows as custom and stays selected"() {
    const pi = open({ profile_flight_page: 'Cockpit' });
    assert.strictEqual(pi.get('global-flight-page').value, 'Cockpit');
    assert.ok(pi.labels('global-flight-page').includes('Cockpit (custom)'), pi.labels('global-flight-page').join(', '));
    pi.change('global-manual', 'hold');
    assert.strictEqual(pi.saved().profile_flight_page, 'Cockpit', 'saving another row kept the name');
    assert.strictEqual(pi.saved().profile_manual, 'hold');
  },

  'choosing a page row saves its value'() {
    const pi = open({});
    pi.change('global-eva-page', 'none');
    assert.strictEqual(pi.saved().profile_eva_page, 'none');
    pi.change('global-submodes-crew', 'false');
    assert.strictEqual(pi.saved().profile_submodes_from_crew, false);
  },

  'a crew row left blank under the old Flight when seat shows Same as pilot seat'() {
    assert.strictEqual(open({ profile_flight_when: 'seat' }).get('global-crew-page').value, 'same');
    assert.strictEqual(
      open({ profile_flight_when: 'seat', profile_crew_page: ' ' }).get('global-crew-page').value,
      'same'
    );
    assert.strictEqual(
      open({ profile_flight_when: 'seat', profile_crew_page: 'Ship' }).get('global-crew-page').value,
      'Ship'
    );
    assert.strictEqual(open({ profile_flight_when: 'pilot' }).get('global-crew-page').value, 'Ship');
  },

  'a gunner row left blank under a saved crew page shows Same as crew seat'() {
    assert.strictEqual(open({ profile_crew_page: 'Mining' }).get('global-gunner-page').value, 'same');
    assert.strictEqual(
      open({ profile_crew_page: 'Mining', profile_gunner_page: ' ' }).get('global-gunner-page').value,
      'same'
    );
    assert.strictEqual(
      open({ profile_crew_page: 'Mining', profile_gunner_page: 'Social' }).get('global-gunner-page').value,
      'Social'
    );
    assert.strictEqual(open({ profile_crew_page: '' }).get('global-gunner-page').value, 'Ship Weapons');
  },

  'a gunner row left blank under the old Flight when seat shows Same as crew seat'() {
    assert.strictEqual(open({ profile_flight_when: 'seat' }).get('global-gunner-page').value, 'same');
    assert.strictEqual(
      open({ profile_flight_when: 'seat', profile_gunner_page: 'Social' }).get('global-gunner-page').value,
      'Social'
    );
    assert.strictEqual(open({ profile_flight_when: 'pilot' }).get('global-gunner-page').value, 'Ship Weapons');
  },

  'a stored page is read as the plugin reads it: trimmed, and same only where the row has one'() {
    const pi = open({ profile_flight_page: ' Ship ', profile_mining_page: 'same', profile_eva_page: ' same ' });
    assert.strictEqual(pi.get('global-flight-page').value, 'Ship');
    assert.ok(!pi.labels('global-flight-page').some((label) => label.endsWith('(custom)')));
    assert.strictEqual(pi.get('global-mining-page').value, 'Mining');
    assert.ok(!pi.labels('global-mining-page').some((label) => label.endsWith('(custom)')));
    assert.strictEqual(pi.get('global-eva-page').value, 'same');
  },

  'a shipped page stored in another case shows as that page and is kept as stored'() {
    const pi = open({ profile_flight_page: 'flight', profile_on_foot_page: ' on foot ' });
    assert.strictEqual(pi.get('global-flight-page').value, 'Flight');
    assert.strictEqual(pi.get('global-on-foot-page').value, 'On Foot');
    assert.ok(!pi.labels('global-flight-page').some((label) => label.endsWith('(custom)')));
    pi.change('global-manual', 'hold');
    assert.strictEqual(pi.saved().profile_flight_page, 'flight');
    assert.strictEqual(pi.saved().profile_on_foot_page, ' on foot ');
  },

  'a delay is saved and shown in tenths of a second'() {
    const pi = open({});
    pi.change('global-switch-delay', '0.25');
    assert.strictEqual(pi.saved().profile_switch_delay, 0.3);
    assert.strictEqual(pi.get('global-switch-delay').value, '0.3');
    pi.change('global-altitude-delay', '2.04');
    assert.strictEqual(pi.saved().profile_altitude_delay, 2);
    assert.strictEqual(pi.get('global-altitude-delay').value, '2');
    pi.change('global-manual-return', '30.5');
    assert.strictEqual(pi.saved().profile_manual_return, 30.5, 'a field without tenths is not rounded');
  },

  'a number out of range or unreadable is not saved and the stored value comes back'() {
    const pi = open({ profile_switch_delay: 2 });
    const before = pi.saves();
    for (const bad of ['7', '-0.1', 'abc', 'NaN', 'Infinity']) {
      pi.change('global-switch-delay', bad);
      assert.strictEqual(pi.saves(), before, bad + ' was saved');
      assert.strictEqual(pi.get('global-switch-delay').value, '2', 'after ' + bad);
    }
    pi.change('global-manual-return', '4');
    assert.strictEqual(pi.saves(), before, 'a return under 5 s was saved');
    assert.strictEqual(pi.get('global-manual-return').value, '', 'an absent value shows empty');
    pi.change('global-switch-delay', '5');
    assert.strictEqual(pi.saved().profile_switch_delay, 5, 'the maximum itself is accepted');
    pi.change('global-manual-return', '600');
    assert.strictEqual(pi.saved().profile_manual_return, 600);
  },

  'a cleared number field goes back to the default'() {
    const pi = open({ profile_switch_delay: 2 });
    assert.strictEqual(pi.get('global-switch-delay').value, '2');
    pi.change('global-switch-delay', '');
    assert.ok(!('profile_switch_delay' in pi.saved()), JSON.stringify(pi.saved()));
    pi.change('global-switch-delay', '0.5');
    assert.strictEqual(pi.saved().profile_switch_delay, 0.5);
  },

  'the return seconds show only for Return after'() {
    const pi = open({ profile_manual: 'stay' });
    assert.strictEqual(pi.get('global-manual-return-row').hidden, true);
    pi.change('global-manual', 'return');
    assert.strictEqual(pi.get('global-manual-return-row').hidden, false);
  },

  'the Decks list names each deck and writes the unticked ones'() {
    const pi = open({ profile_decks_off: ['GONE'] }, [
      { id: 'DECK-A', name: 'Desk', type: 7 },
      { id: 'DECK-B', name: 'Stream', type: 13 },
    ]);
    const box = pi.get('global-decks');
    const ticks = box.querySelectorAll('input[data-device]');
    assert.strictEqual(ticks.length, 2);
    assert.ok(ticks.every((tick) => tick.checked && !tick.disabled));
    assert.deepStrictEqual(
      box.querySelectorAll('span').map((label) => label.textContent),
      ['Desk (Stream Deck +)', 'Stream (Stream Deck + XL)']
    );

    ticks[1].checked = false;
    ticks[1].dispatch('change');
    assert.deepStrictEqual(pi.saved().profile_decks_off, ['GONE', 'DECK-B'], 'an unplugged deck keeps its setting');

    ticks[1].checked = true;
    ticks[1].dispatch('change');
    assert.deepStrictEqual(pi.saved().profile_decks_off, ['GONE']);
  },

  'with no deck connected the Decks list says so'() {
    for (const devices of [[], undefined]) {
      const box = open({}, devices).get('global-decks');
      assert.strictEqual(box.querySelectorAll('input[data-device]').length, 0);
      assert.deepStrictEqual(box.querySelectorAll('span').map((label) => label.textContent), ['No deck connected']);
    }
  },

  'a device without an id is skipped and one without a type shows its bare name'() {
    const box = open({}, [
      { id: '', name: 'Blank', type: 7 },
      { name: 'Nameless', type: 7 },
      { id: 42, name: 'Number', type: 7 },
      { id: 'DECK-C', name: 'Phone' },
    ]).get('global-decks');
    const ticks = box.querySelectorAll('input[data-device]');
    assert.deepStrictEqual(ticks.map((tick) => tick.dataset.device), ['DECK-C']);
    assert.deepStrictEqual(box.querySelectorAll('span').map((label) => label.textContent), ['Phone']);
  },

  'Reset writes every auto-switch default and drops the old Flight when'() {
    const pi = open({
      profile_flight_page: 'Cockpit',
      profile_flight_when: 'seat',
      profile_decks_off: ['DECK-A'],
      profile_manual: 'hold',
      dead_timeout: 10,
    });
    pi.get('global-profiles-reset').dispatch('click');
    assert.deepStrictEqual(pi.saved(), Object.assign({ dead_timeout: 10 }, DEFAULTS));
    assert.strictEqual(pi.get('global-flight-page').value, 'Flight');
    assert.ok(!pi.labels('global-flight-page').includes('Cockpit (custom)'));
  },

  'theme_rows_round_trip'() {
    const pi = open({ theme_accent: '#112233' });
    assert.strictEqual(pi.get('global-theme-accent').value, '#112233');
    assert.strictEqual(pi.get('global-theme-accent').disabled, false);
    pi.change('global-theme-mode', '#ff0000');
    assert.strictEqual(pi.saved().theme_mode, '#ff0000');
    assert.strictEqual(pi.saved().theme_accent, '#112233');
  },

  'reset_theme_restores_defaults'() {
    const pi = open({ theme_mode: '#ff0000', theme_face: '#000000', dead_timeout: 10 });
    pi.get('global-theme-reset').dispatch('click');
    assert.deepStrictEqual(pi.saved(), Object.assign({ dead_timeout: 10 }, THEME, { theme_mode: THEME.theme_mode }));
    assert.strictEqual(pi.get('global-theme-mode').value, THEME.theme_mode);
    assert.strictEqual(pi.get('global-theme-face').value, THEME.theme_face);
  },
};

tests['a plugin message keeps installed_decks in the saved globals']= function () {
  const pi = open({});
  pi.plugin({ source: 'none', installed_decks: ['DECK-1', 'DECK-2'] });
  pi.change('global-manual', 'hold');
  assert.deepStrictEqual(pi.saved().installed_decks, ['DECK-1', 'DECK-2']);
};

tests['the source hint names the channel']= function () {
  const pi = open({});
  const hint = pi.get('global-passphrase-source');
  pi.plugin({ source: 'none', passphrase_source: { game: 'LIVE' } });
  assert.strictEqual(hint.hidden, false);
  assert.strictEqual(hint.textContent, 'Using the passphrase from the game (LIVE).');
  pi.plugin({ source: 'none', passphrase_source: 'manual' });
  assert.strictEqual(hint.hidden, false);
  assert.strictEqual(hint.textContent, 'Game profile not found; using the passphrase below.');
  pi.get('global-passphrase-from-game').checked = false;
  pi.plugin({ source: 'none', passphrase_source: 'manual' });
  assert.strictEqual(hint.hidden, true);
  pi.plugin({ source: 'none', passphrase_source: { game: 'LIVE' } });
  pi.plugin({ source: 'none', passphrase_source: null });
  assert.strictEqual(hint.hidden, true);
};

tests['the launch checkbox saves a boolean and defaults on']= function () {
  const pi = open({});
  assert.strictEqual(pi.get('global-profile-on-launch').checked, true);
  pi.get('global-profile-on-launch').checked = false;
  pi.get('global-profile-on-launch').dispatch('change');
  assert.strictEqual(pi.saved().profile_on_launch, false);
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
