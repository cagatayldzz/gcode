// The gallery: every registered screen as a thumbnail, grouped, with search, theme switches and a large view.
const root = document.getElementById('gallery');
const groups = [...new Set(SCREENS.map((s) => s.group))];
root.innerHTML = groups.map((g) => `<section><h2>${g}</h2><div class="grid">${SCREENS.map((s, i) => (s.group === g ? `<div class="card" data-i="${i}"><div class="thumb">${s.render()}</div><small>${String(i + 1).padStart(3, '0')} · ${s.title}</small></div>` : '')).join('')}</div></section>`).join('');
document.getElementById('count').textContent = `${SCREENS.length} screens`;

// Filter cards by title or group and hide emptied groups.
document.getElementById('q').addEventListener('input', (e) => {
  const q = e.target.value.toLowerCase();
  document.querySelectorAll('section').forEach((section) => {
    let shown = 0;
    section.querySelectorAll('.card').forEach((card) => {
      const s = SCREENS[card.dataset.i];
      card.hidden = !`${s.group} ${s.title}`.toLowerCase().includes(q);
      shown += card.hidden ? 0 : 1;
    });
    section.hidden = !shown;
  });
});
for (const key of ['mode', 'palette']) {
  document.getElementById(key).addEventListener('change', (e) => (document.documentElement.dataset[key] = e.target.value));
}

// The large view: the arrow keys walk the screens and Escape closes it.
let open = null;
function zoom(i) {
  document.querySelector('.zoom')?.remove();
  open = i;
  if (i === null) return;
  const scale = Math.min((innerWidth - 60) / 1440, (innerHeight - 80) / 900, 1);
  const s = SCREENS[i];
  document.body.insertAdjacentHTML('beforeend', `<div class="zoom"><div>${s.group} · ${s.title} (← → Esc)</div><div class="frame" style="width:${1440 * scale}px;height:${900 * scale}px">${s.render()}</div></div>`);
  document.querySelector('.zoom .win').style.transform = `scale(${scale})`;
  document.querySelector('.zoom').addEventListener('click', () => zoom(null));
}
root.addEventListener('click', (e) => {
  const card = e.target.closest('.card');
  if (card) zoom(Number(card.dataset.i));
});
addEventListener('keydown', (e) => {
  if (open === null) return;
  if (e.key === 'Escape') zoom(null);
  if (e.key === 'ArrowRight') zoom((open + 1) % SCREENS.length);
  if (e.key === 'ArrowLeft') zoom((open + SCREENS.length - 1) % SCREENS.length);
});
