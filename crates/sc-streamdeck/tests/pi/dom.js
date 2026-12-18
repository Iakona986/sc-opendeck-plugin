// The stub DOM the Property Inspector harnesses load pi.js into: only what pi.js touches.

'use strict';

class Element {
  constructor(tag) {
    this.tagName = tag;
    this.childNodes = [];
    this.dataset = {};
    this.style = {};
    this.parentNode = null;
    this.attributes = {};
    this.listeners = {};
    this.hidden = false;
    this.disabled = false;
    this.selected = false;
    this.multiple = false;
    this.type = '';
    this.label = '';
    this._text = '';
    this._value = '';
  }

  appendChild(child) {
    child.parentNode = this;
    this.childNodes.push(child);
    return child;
  }

  setAttribute(name, value) {
    this.attributes[name] = value;
  }

  insertBefore(child, reference) {
    const at = reference ? this.childNodes.indexOf(reference) : 0;
    this.childNodes.splice(at < 0 ? this.childNodes.length : at, 0, child);
    return child;
  }

  // pi.js finds a picker's hint as `<select id>-hint`, so the id must read back as a property.
  get id() {
    return this.attributes.id || '';
  }

  get firstChild() {
    return this.childNodes[0] || null;
  }

  // Assigning '' is how pi.js empties the picker, and a stub that kept the old <option>s would
  // make every "the list was replaced" assertion pass vacuously.
  set textContent(text) {
    this._text = text;
    this.childNodes = [];
  }

  get textContent() {
    return this._text;
  }

  set value(value) {
    if (this.tagName !== 'select') {
      this._value = value;
      return;
    }
    // The behaviour the binding-preservation rule exists for: a <select> cannot hold a value it
    // has no <option> for, and silently blanks instead.
    const match = this.options.find((option) => option.value === value);
    this._value = match ? value : '';
    for (const option of this.options) {
      option.selected = match ? option.value === value : false;
    }
  }

  get value() {
    return this._value;
  }

  get options() {
    const found = [];
    const walk = (node) => {
      for (const child of node.childNodes) {
        if (child.tagName === 'option') {
          found.push(child);
        }
        walk(child);
      }
    };
    walk(this);
    return found;
  }

  get selectedOptions() {
    return this.options.filter((option) => option.selected);
  }

  addEventListener(type, handler) {
    (this.listeners[type] = this.listeners[type] || []).push(handler);
  }

  // Bubbles to every ancestor, as the app's webview does.
  dispatch(type) {
    for (let node = this; node; node = node.parentNode) {
      for (const handler of node.listeners[type] || []) {
        handler();
      }
    }
  }

  closest(selector) {
    for (let node = this; node; node = node.parentNode) {
      if (node.matches(selector)) {
        return node;
      }
    }
    return null;
  }

  matches(selector) {
    const attribute = selector.match(/^(\w*)\[([\w-]+)(?:="([^"]*)")?\]$/);
    if (attribute) {
      const [, tag, name, value] = attribute;
      if (tag && tag !== this.tagName) {
        return false;
      }
      const key = name.startsWith('data-')
        ? name.slice(5).replace(/-(\w)/g, (_, c) => c.toUpperCase())
        : null;
      const held = key ? this.dataset[key] : this.attributes[name];
      if (held === undefined) {
        return false;
      }
      return value === undefined || held === value;
    }
    if (selector.startsWith('.')) {
      return (this.attributes.class || '').split(' ').includes(selector.slice(1));
    }
    if (selector.startsWith('#')) {
      return this.attributes.id === selector.slice(1);
    }
    return this.tagName === selector;
  }

  querySelectorAll(selector) {
    const found = [];
    const walk = (node) => {
      for (const child of node.childNodes) {
        if (child.matches(selector)) {
          found.push(child);
        }
        walk(child);
      }
    };
    walk(this);
    return found;
  }

  querySelector(selector) {
    return this.querySelectorAll(selector)[0] || null;
  }
}

function element(tag, id, attributes = {}) {
  const node = new Element(tag);
  if (id) {
    node.attributes.id = id;
  }
  for (const [name, value] of Object.entries(attributes)) {
    if (name.startsWith('data-')) {
      node.dataset[name.slice(5).replace(/-(\w)/g, (_, c) => c.toUpperCase())] = value;
    } else {
      node.attributes[name] = value;
    }
  }
  return node;
}

module.exports = { Element, element };
