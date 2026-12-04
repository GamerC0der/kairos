(() => {
  const form = document.getElementById('badgeform');
  if (!form) return;
  const md = document.getElementById('badgemd');
  const draw = () => {
    const f = Object.fromEntries(new FormData(form));
    const q = f.project ? `?project=${encodeURIComponent(f.project)}` : '';
    md.value = `[![Kairos](${form.dataset.url}/badge.svg${q})](${form.dataset.url}${f.project ? `/p/${f.project}` : ''})`;
    document.getElementById('badgeimg').src = `${form.dataset.src}?${new URLSearchParams({ project: f.project, label: f.label, range: f.range })}`;
  };
  form.addEventListener('input', draw);
  md.addEventListener('focus', () => md.select());
  draw();
})();

(() => {
  const select = document.getElementById('timezone');
  if (!select) return;

  let zone;
  try {
    zone = Intl.DateTimeFormat().resolvedOptions().timeZone;
  } catch {
    return;
  }
  if (!zone || select.dataset.current !== 'UTC' || zone === 'UTC') return;

  const index = [...select.options].findIndex((option) => option.value === zone);
  if (index === -1) return;
  select.selectedIndex = index;
  document.getElementById('tzdetected').textContent = zone;
  document.getElementById('tznote').hidden = false;
})();
