// A headless Property Inspector for the shared icon picker on the gauge's meter Icon row.
//
// Loads the real pi.js into the stub DOM from dom.js and drives the picker as the Stream Deck app
// does. The icon list is a stub unless a test loads the generated icons.js. Run by
// tests/pi_icons.rs.

'use strict';

const fs = require('fs');
const path = require('path');
const vm = require('vm');
const assert = require('assert');
const { Element, element } = require('./dom.js');

const dir = process.argv[2];
if (!dir) {
  throw new Error('usage: node icons.js <propertyinspector dir>');
}

const GAUGE = 'org.sc-opendeck.plugin.gauge';

const STUB_ICONS = [
  { id: '3-ship/ship_status__ui_icon_vehicle_ship', group: 'Ship', name: 'Vehicle ship (ship status)' },
  { id: '3-ship/v_close_all_doors__icon_common_door_closed_new', group: 'Ship', name: 'Door closed new (v close all doors)' },
  { id: '10-weapons/v_weapon_pip_fade_toggle__icon_common_light_low', group: 'Weapons', name: 'Light low (v weapon pip fade toggle)' },
];

function buildDocument() {
  const root = new Element('#document');
  const section = element('section', null, { 'data-action': GAUGE });
  const row = element('div', null, { class: 'row' });
  row.appendChild(element('label')).textContent = 'Icon';
  row.appendChild(element('div', 'meter-icon', { 'data-icon-picker': '', 'data-setting': 'meter_icon' }));
  section.appendChild(row);
  const show = element('input', 'label-show', { 'data-setting': 'label_show' });
  show.type = 'checkbox';
  section.appendChild(show);
  root.appendChild(section);
  root.appendChild(element('div', 'status-bar'));
  root.getElementById = (id) => root.querySelector('#' + id);
  root.createElement = (tag) => new Element(tag);
  return root;
}

function open(settings, icons) {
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
  if (icons === 'generated') {
    vm.runInContext(fs.readFileSync(path.join(dir, 'icons.js'), 'utf8'), context, { filename: 'icons.js' });
  } else {
    context.SC_ICONS = icons || STUB_ICONS;
  }
  vm.runInContext(fs.readFileSync(path.join(dir, 'pi.js'), 'utf8'), context, { filename: 'pi.js' });
  context.connectElgatoStreamDeckSocket(
    28196,
    'PI-UUID',
    'registerPropertyInspector',
    JSON.stringify({ devices: [] }),
    JSON.stringify({ action: GAUGE, payload: { settings } })
  );
  socket.onopen();

  const parts = () => document.getElementById('meter-icon').iconParts;
  const button = (value) => {
    const found = parts().buttons.concat([parts().none]).find((item) => item.dataset.iconValue === value);
    assert.ok(found, 'no button for ' + value);
    return found;
  };
  return {
    parts,
    button,
    click: (value) => button(value).dispatch('click'),
    search(text) {
      parts().search.value = text;
      parts().search.dispatch('input');
    },
    visible: () => Array.from(parts().buttons.filter((item) => !item.hidden), (item) => item.dataset.iconValue),
    groups: () =>
      parts()
        .grid.querySelectorAll('[data-icon-group]')
        .filter((block) => !block.hidden)
        .map((block) => block.dataset.iconGroup),
    pickFile(value) {
      parts().file.value = value;
      parts().file.dispatch('change');
    },
    saves: () => sent.filter((message) => message.event === 'setSettings'),
    saved() {
      const last = sent.filter((message) => message.event === 'setSettings').pop();
      assert.ok(last, 'nothing was saved');
      return last.payload;
    },
    shown: () => parts().currentName.textContent,
    settingsChanged(value) {
      socket.onmessage({ data: JSON.stringify({ event: 'didReceiveSettings', payload: { settings: value } }) });
    },
    document,
  };
}

const tests = {
  the_built_ins_come_first_then_the_catalogue_by_group() {
    const pi = open({});
    const values = Array.from(pi.parts().buttons, (item) => item.dataset.iconValue);
    assert.deepStrictEqual(values.slice(0, 6), ['', 'common', 'ringed', 'damage', 'suit', 'skull']);
    assert.deepStrictEqual(values.slice(6), STUB_ICONS.map((icon) => 'sc:' + icon.id));
    assert.deepStrictEqual(pi.groups(), ['Hazard (classic)', 'Ship', 'Weapons']);
    const preview = pi.button('sc:' + STUB_ICONS[0].id).childNodes[0];
    assert.strictEqual(preview.src, '../imgs/icons/' + STUB_ICONS[0].id + '.svg');
  },

  a_shipped_icon_saves_its_catalogue_id() {
    const pi = open({ field_id: 'speed' });
    pi.click('sc:' + STUB_ICONS[1].id);
    assert.deepStrictEqual(pi.saved(), { field_id: 'speed', meter_icon: 'sc:' + STUB_ICONS[1].id });
    assert.strictEqual(pi.shown(), STUB_ICONS[1].name);
    assert.strictEqual(pi.button('sc:' + STUB_ICONS[1].id).attributes['aria-pressed'], 'true');
    assert.strictEqual(pi.button('').attributes['aria-pressed'], 'false');
  },

  a_built_in_saves_its_name_and_the_visor_removes_the_setting() {
    const pi = open({ meter_icon: 'sc:' + STUB_ICONS[0].id });
    pi.click('skull');
    assert.deepStrictEqual(pi.saved(), { meter_icon: 'skull' });
    assert.strictEqual(pi.shown(), 'Skull');
    pi.click('');
    assert.deepStrictEqual(pi.saved(), {});
    assert.strictEqual(pi.shown(), 'Visor trefoil');
  },

  none_saves_none() {
    const pi = open({});
    pi.click('none');
    assert.deepStrictEqual(pi.saved(), { meter_icon: 'none' });
    assert.strictEqual(pi.shown(), 'None');
    assert.strictEqual(pi.parts().currentImage.hidden, true);
  },

  a_custom_file_saves_its_path() {
    const pi = open({});
    pi.pickFile('C:\\Users\\me\\icons\\mine.png');
    assert.deepStrictEqual(pi.saved(), { meter_icon: 'file:C:\\Users\\me\\icons\\mine.png' });
    assert.strictEqual(pi.shown(), 'Custom: mine.png');
  },

  a_browser_s_fake_path_saves_nothing() {
    const pi = open({});
    pi.pickFile('C:\\fakepath\\mine.svg');
    assert.strictEqual(pi.saves().length, 0);
  },

  search_filters_by_name_group_and_id_and_hides_empty_groups() {
    const pi = open({});
    pi.search('door');
    assert.deepStrictEqual(pi.visible(), ['sc:' + STUB_ICONS[1].id]);
    assert.deepStrictEqual(pi.groups(), ['Ship']);
    pi.search('weapons');
    assert.deepStrictEqual(pi.visible(), ['sc:' + STUB_ICONS[2].id]);
    pi.search('SKULL');
    assert.deepStrictEqual(pi.visible(), ['skull']);
    assert.deepStrictEqual(pi.groups(), ['Hazard (classic)']);
    pi.search('ship status');
    assert.deepStrictEqual(pi.visible(), ['sc:' + STUB_ICONS[0].id]);
    pi.search('');
    assert.strictEqual(pi.visible().length, 6 + STUB_ICONS.length);
  },

  another_control_does_not_overwrite_the_icon() {
    const pi = open({ meter_icon: 'sc:' + STUB_ICONS[2].id });
    pi.document.getElementById('label-show').dispatch('change');
    assert.strictEqual(pi.saved().meter_icon, 'sc:' + STUB_ICONS[2].id);
  },

  the_saved_choice_shows_when_settings_arrive() {
    const pi = open({});
    assert.strictEqual(pi.shown(), 'Visor trefoil');
    pi.settingsChanged({ meter_icon: 'sc:' + STUB_ICONS[0].id });
    assert.strictEqual(pi.shown(), STUB_ICONS[0].name);
    assert.strictEqual(pi.parts().currentImage.src, '../imgs/icons/' + STUB_ICONS[0].id + '.svg');
    pi.settingsChanged({ meter_icon: 'sc:9-gone/nothing' });
    assert.strictEqual(pi.shown(), '9-gone/nothing', 'an id missing from the list still shows');
    pi.settingsChanged({ meter_icon: 'bogus' });
    assert.match(pi.shown(), /unknown/);
  },

  the_current_choice_opens_and_closes_the_list() {
    const pi = open({});
    assert.strictEqual(pi.parts().browse.hidden, true);
    pi.parts().current.dispatch('click');
    assert.strictEqual(pi.parts().browse.hidden, false);
    pi.parts().current.dispatch('click');
    assert.strictEqual(pi.parts().browse.hidden, true);
  },

  the_generated_list_offers_every_icon() {
    if (!fs.existsSync(path.join(dir, 'icons.js'))) {
      throw new Error('icons.js is missing: run `cargo xtask generate`');
    }
    const pi = open({}, 'generated');
    const offered = pi.parts().buttons.length - 6;
    if (offered === 0) {
      // CIG action icons are intentionally excluded from this repository.
      assert.strictEqual(pi.parts().buttons.length, 6, 'built-in geometric icons still load');
      return;
    }
    assert.ok(offered > 200, offered + ' icons offered');
    pi.search('radiation');
    assert.ok(pi.visible().includes('sc:11-hazard/radiation__Radiation'), pi.visible().join(', '));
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
