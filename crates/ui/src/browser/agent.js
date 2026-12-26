// Does one thing an assistant asked of the page and answers with `{ ok }` or `{ error }`. Elements found by a snapshot are kept
// on the window under their number until the next snapshot, so that a later call can act on them.
(function (request) {
  const interactive = 'a[href],button,input,textarea,select,summary,[contenteditable=""],[contenteditable="true"],[onclick],' +
    '[tabindex]:not([tabindex="-1"]),[role=button],[role=link],[role=checkbox],[role=radio],[role=switch],[role=tab],' +
    '[role=menuitem],[role=option],[role=combobox],[role=textbox]';
  const limit = 500;
  const textLimit = 20000;
  const clean = (text) => (text || '').replace(/\s+/g, ' ').trim().slice(0, 100);
  const shown = (element) => element.getClientRects().length > 0 && getComputedStyle(element).visibility !== 'hidden';

  // Open shadow trees and frames of the same origin are part of what the user sees.
  const walk = (root, visit) => {
    for (const element of root.querySelectorAll('*')) {
      visit(element);
      if (element.shadowRoot) walk(element.shadowRoot, visit);
      if (element.tagName === 'IFRAME' && element.contentDocument) walk(element.contentDocument, visit);
    }
  };

  const nameOf = (element) => clean(element.getAttribute('aria-label') || (element.labels && element.labels[0] && element.labels[0].innerText) ||
    element.innerText || element.getAttribute('placeholder') || element.getAttribute('title') || element.getAttribute('alt') ||
    element.getAttribute('name'));

  const snapshot = () => {
    const found = [];
    const lines = [`${document.title}`, location.href];
    walk(document, (element) => {
      if (lines.length > limit || !shown(element)) return;
      if (/^H[1-4]$/.test(element.tagName)) lines.push(`## ${clean(element.innerText)}`);
      if (!element.matches(interactive)) return;
      found.push(element);
      let line = `[${found.length}] ${element.getAttribute('role') || element.tagName.toLowerCase()}`;
      if (element.type && element.tagName === 'INPUT') line += `:${element.type}`;
      line += ` "${nameOf(element)}"`;
      // A password is never read back.
      if ('value' in element && element.value && element.type !== 'password' && element.tagName !== 'BUTTON') line += ` value="${clean(element.value)}"`;
      if (element.checked) line += ' checked';
      if (element.disabled) line += ' disabled';
      lines.push(line);
    });
    if (lines.length > limit) lines.push('… more elements; scroll or use `read`.');
    window.__agentElements = found;
    return lines.join('\n');
  };

  const element = () => {
    const found = (window.__agentElements || [])[request.ref - 1];
    if (!found || !found.isConnected) throw new Error('No element has that ref now; take a new snapshot.');
    return found;
  };

  const click = () => {
    const target = element();
    if (target.disabled) throw new Error('The element is disabled.');
    target.scrollIntoView({ block: 'center', inline: 'center' });
    const at = target.getBoundingClientRect();
    const where = { bubbles: true, cancelable: true, composed: true, button: 0, clientX: at.x + at.width / 2, clientY: at.y + at.height / 2 };
    target.dispatchEvent(new PointerEvent('pointerdown', where));
    target.dispatchEvent(new MouseEvent('mousedown', where));
    if (target.focus) target.focus();
    target.dispatchEvent(new PointerEvent('pointerup', where));
    target.dispatchEvent(new MouseEvent('mouseup', where));
    target.click();
    return `Clicked "${nameOf(target)}".`;
  };

  const press = (target, key) => {
    const event = { key, code: key, bubbles: true, cancelable: true, composed: true };
    const allowed = target.dispatchEvent(new KeyboardEvent('keydown', event));
    // A made-up key does nothing by itself, so what Enter would do is done here.
    if (allowed && key === 'Enter') {
      if (target.form) target.form.requestSubmit();
      else if (target.matches('a[href],button')) target.click();
    }
    target.dispatchEvent(new KeyboardEvent('keyup', event));
  };

  const type = () => {
    const target = element();
    target.scrollIntoView({ block: 'center' });
    target.focus();
    const text = String(request.text);
    if (target.tagName === 'SELECT') {
      const option = [...target.options].find((one) => one.value === text || clean(one.text) === clean(text));
      if (!option) throw new Error(`No such option. There are: ${[...target.options].map((one) => clean(one.text)).join(', ')}`);
      target.value = option.value;
    } else if ('value' in target) {
      // Frameworks watch the element's own setter, so the one of its kind is called instead of assigning.
      const kind = target.tagName === 'TEXTAREA' ? HTMLTextAreaElement : HTMLInputElement;
      Object.getOwnPropertyDescriptor(kind.prototype, 'value').set.call(target, text);
    } else if (target.isContentEditable) {
      document.execCommand('selectAll');
      document.execCommand('insertText', false, text);
    } else {
      throw new Error('The element takes no text.');
    }
    if (!target.isContentEditable) {
      target.dispatchEvent(new Event('input', { bubbles: true }));
      target.dispatchEvent(new Event('change', { bubbles: true }));
    }
    if (request.submit) press(target, 'Enter');
    return 'Typed.';
  };

  const scroll = () => {
    if (request.ref) {
      element().scrollIntoView({ block: 'center' });
      return 'Scrolled to the element.';
    }
    const page = window.innerHeight * 0.8;
    const to = { top: -1e9, bottom: 1e9, up: -page, down: page }[request.direction || 'down'];
    window.scrollBy(0, to);
    return `Scrolled; ${Math.round(window.scrollY)} of ${document.documentElement.scrollHeight} pixels.`;
  };

  const read = () => {
    const text = (document.body && document.body.innerText) || '';
    const from = request.offset || 0;
    const more = text.length > from + textLimit ? `\n… ${text.length - from - textLimit} more characters; read with offset ${from + textLimit}.` : '';
    return `${location.href}\n\n${text.slice(from, from + textLimit)}${more}`;
  };

  // Only a text goes back: the system's view cannot carry every value of a script, such as a date.
  const evaluate = () => {
    const value = (0, eval)(String(request.script));
    return typeof value === 'string' ? value : String(JSON.stringify(value));
  };

  const actions = {
    evaluate,
    snapshot,
    read,
    click,
    type,
    scroll,
    press: () => {
      press(request.ref ? element() : document.activeElement || document.body, request.key);
      return `Pressed ${request.key}.`;
    },
    contains: () => (((document.body && document.body.innerText) || '').includes(request.text) ? 'yes' : ''),
  };
  try {
    return { ok: actions[request.action]() };
  } catch (error) {
    return { error: String(error.message || error) };
  }
})
