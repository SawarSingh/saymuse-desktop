// The recording pill: state and waveform levels come from src-tauri/src/indicator.rs.
  const BARS = 16;
  const levels = new Array(BARS).fill(0);
  const wave = document.getElementById('wave');
  for (let i = 0; i < BARS; i++) {
    const bar = document.createElement('i');
    // Each bar shows its own slice of the lilac → coral gradient.
    bar.style.backgroundPosition = `${-(i * 6)}px 0`;
    wave.appendChild(bar);
  }
  const bars = [...wave.children];
  const $ = id => document.getElementById(id);
  const pill = $('pill');

  function draw() { bars.forEach((b, i) => { b.style.height = `${4 + levels[i] * 20}px`; }); }

  function render(s) {
    if (s.mode === 'hidden') { pill.classList.remove('on'); pill.classList.add('off'); return; }
    pill.classList.remove('off');
    $('listening').hidden = s.mode !== 'listening';
    $('thinking').hidden = s.mode !== 'transcribing';
    $('wand').hidden = s.mode !== 'polishing';
    const text = { transcribing: 'Transcribing', polishing: 'Polishing', message: s.text }[s.mode];
    $('label').hidden = !text;
    $('label').textContent = text || '';
    $('hint').hidden = !(s.mode === 'listening' && s.handsFree);
    $('hint').textContent = `Hands-free · tap ${s.hotkey} to finish`;
    if (s.mode === 'listening') { levels.fill(0); draw(); }
    requestAnimationFrame(() => pill.classList.add('on'));
  }

  // Lets the page be opened in a normal browser to check the look: indicator.html?demo
  if (location.search.includes('demo') || !window.__TAURI__) {
    document.body.style.background = '#e9e7f2';
    render({ mode: 'listening', handsFree: location.search.includes('handsfree'), hotkey: 'Right Ctrl' });
    setInterval(() => { levels.shift(); levels.push(Math.random() * 0.9); draw(); }, 60);
  } else {
    const { listen } = window.__TAURI__.event;
    listen('indicator-state', e => render(e.payload));
    listen('indicator-level', e => { levels.shift(); levels.push(e.payload); draw(); });
  }
