// Tells a paired phone what the page on screen is and does what it asks there; answers `{ ok }` or `{ error }`. A touch names the
// page it was made on and is refused when the page is another by now, and nothing is done on a page that asks for a password, a
// one-time code or a payment card.
(function (request) {
  const secret = 'input[type=password],input[autocomplete^="cc-"],input[autocomplete="one-time-code"],' +
    'input[autocomplete="current-password"],input[autocomplete="new-password"]';
  const shown = (element) => element.getClientRects().length > 0 && getComputedStyle(element).visibility !== 'hidden';

  // Open shadow trees and frames of the same origin are part of what the user sees.
  const sensitive = (root) => {
    for (const element of root.querySelectorAll('*')) {
      if (element.matches(secret) && shown(element)) return true;
      if (element.shadowRoot && sensitive(element.shadowRoot)) return true;
      if (element.tagName === 'IFRAME' && element.contentDocument && sensitive(element.contentDocument)) return true;
    }
    return false;
  };

  const state = () => ({
    // A new document has no mark yet, so it never passes for the one before.
    mark: window.__phoneMark || (window.__phoneMark = Math.random().toString(36).slice(2)),
    href: location.href,
    width: Math.round(window.innerWidth),
    height: Math.round(window.innerHeight),
    x: Math.round(window.scrollX),
    y: Math.round(window.scrollY),
    sensitive: sensitive(document),
  });

  // The element at a place of the viewport, inside shadow trees and frames of the same origin.
  const at = (x, y) => {
    let found = document.elementFromPoint(x, y);
    while (found) {
      if (found.shadowRoot) {
        const inner = found.shadowRoot.elementFromPoint(x, y);
        if (!inner || inner === found) break;
        found = inner;
      } else if (found.tagName === 'IFRAME') {
        if (!found.contentDocument) throw new Error('This part of the page can only be used on the computer.');
        const box = found.getBoundingClientRect();
        x -= box.x + found.clientLeft;
        y -= box.y + found.clientTop;
        const inner = found.contentDocument.elementFromPoint(x, y);
        if (!inner) break;
        found = inner;
      } else {
        break;
      }
    }
    return { element: found, x, y };
  };

  const focused = () => {
    let element = document.activeElement;
    for (;;) {
      const inner = element && (element.shadowRoot ? element.shadowRoot.activeElement :
        element.tagName === 'IFRAME' && element.contentDocument ? element.contentDocument.activeElement : null);
      if (!inner) return element;
      element = inner;
    }
  };

  const editable = (element) => element && (element.isContentEditable || element.tagName === 'TEXTAREA' ||
    (element.tagName === 'INPUT' && !['button', 'checkbox', 'file', 'radio', 'reset', 'submit'].includes(element.type)));

  const tap = (place) => {
    const { element: target, x, y } = at(place.x, place.y);
    if (!target) return;
    // A file is chosen and saved on the computer only.
    const label = target.closest('label');
    if (target.closest('input[type=file]') || (label && label.control && label.control.type === 'file') ||
        target.closest('a[download]')) {
      throw new Error('Files are uploaded and downloaded on the computer.');
    }
    if (target.closest(':disabled')) return;
    const where = { bubbles: true, cancelable: true, composed: true, button: 0, clientX: x, clientY: y };
    target.dispatchEvent(new PointerEvent('pointerdown', where));
    target.dispatchEvent(new MouseEvent('mousedown', where));
    const focusable = target.closest('input,textarea,select,button,a[href],[tabindex],[contenteditable]');
    if (focusable) focusable.focus();
    else if (document.activeElement) document.activeElement.blur();
    target.dispatchEvent(new PointerEvent('pointerup', where));
    target.dispatchEvent(new MouseEvent('mouseup', where));
    if (target.click) target.click();
    else target.dispatchEvent(new MouseEvent('click', where));
  };

  // The nearest thing around the place that scrolls that way, else the page.
  const scroll = (place, dx, dy) => {
    let { element } = at(place.x, place.y);
    for (; element && element !== element.ownerDocument.scrollingElement; element = element.parentElement) {
      const style = getComputedStyle(element);
      const down = dy && /(auto|scroll)/.test(style.overflowY) && element.scrollHeight > element.clientHeight;
      const across = dx && /(auto|scroll)/.test(style.overflowX) && element.scrollWidth > element.clientWidth;
      if (down || across) {
        element.scrollBy(dx, dy);
        return;
      }
    }
    window.scrollBy(dx, dy);
  };

  const text = (words) => {
    if (!editable(focused())) throw new Error('Tap a text field first.');
    // Goes through the browser's own editing, so that the page hears it like typing.
    const owner = focused().ownerDocument;
    owner.execCommand('insertText', false, words);
  };

  const press = (name) => {
    const target = focused() || document.body;
    const key = { enter: 'Enter', backspace: 'Backspace', escape: 'Escape' }[name];
    if (!key) throw new Error('No such key.');
    const event = { key, code: key, bubbles: true, cancelable: true, composed: true };
    const allowed = target.dispatchEvent(new KeyboardEvent('keydown', event));
    // A made-up key does nothing by itself, so what it would do is done here.
    if (allowed && key === 'Enter') {
      if (target.tagName === 'TEXTAREA' || target.isContentEditable) target.ownerDocument.execCommand('insertLineBreak');
      else if (target.form) target.form.requestSubmit();
      else if (target.matches('a[href],button')) target.click();
    } else if (allowed && key === 'Backspace' && editable(target)) {
      target.ownerDocument.execCommand('delete');
    }
    target.dispatchEvent(new KeyboardEvent('keyup', event));
  };

  try {
    const now = state();
    if (request.action === 'state') return { ok: now };
    const seen = request.seen;
    // A scroll may follow another one before the next picture, so only a tap and a key depend on where the page is scrolled.
    const same = now.mark === seen.mark && now.href === seen.href && now.width === seen.width && now.height === seen.height &&
      (request.action !== 'tap' || (now.x === seen.x && now.y === seen.y));
    if (!same) return { error: 'stale' };
    const field = focused();
    if (now.sensitive || (field && field.matches && field.matches(secret))) return { error: 'sensitive' };
    const share = (part, length) => (part / 10000) * length;
    const place = request.x === undefined ? null : { x: share(request.x, now.width), y: share(request.y, now.height) };
    if (request.action === 'tap') tap(place);
    else if (request.action === 'scroll') scroll(place, share(request.dx, now.width), share(request.dy, now.height));
    else if (request.action === 'text') text(String(request.text));
    else if (request.action === 'key') press(request.key);
    else return { error: 'Unknown action.' };
    return { ok: state() };
  } catch (error) {
    return { error: String(error.message || error) };
  }
})
