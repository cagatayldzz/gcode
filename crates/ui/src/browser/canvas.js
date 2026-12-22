// The view draws no background of its own, so that it does not flash white while the window is resized. A page that sets none
// either expects the usual white one, which it is given here once it has been read.
document.addEventListener('DOMContentLoaded', () => {
  const clear = (element) => !element || getComputedStyle(element).backgroundColor === 'rgba(0, 0, 0, 0)';
  if (clear(document.documentElement) && clear(document.body)) {
    document.documentElement.style.backgroundColor = 'white';
  }
});
