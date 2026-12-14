/** Subtitle grouping, viral presets, 1-to-1 coordinate positioning, and interactive word editor. */

const EMOJI_MAP = {
  fire: '🔥', огонь: '🔥', жесть: '🔥', top: '🔥', топ: '🔥',
  money: '💰', cash: '💸', деньги: '💰', прибыль: '💰', dollar: '💵',
  ai: '🤖', ии: '🤖', нейро: '🤖', game: '🎮', игр: '🎮', gaming: '🎮',
  win: '🏆', побед: '🏆', fast: '⚡', быстр: '⚡', шок: '😱',
  crazy: '🤯', insane: '🤯', rocket: '🚀', прорыв: '🚀',
  секрет: '🤫', secret: '🤫', warning: '⚠️', ошибк: '❌', mistake: '❌',
};

function maybeAddEmoji(word) {
  const low = word.toLowerCase().replace(/[^a-zA-Zа-яА-ЯёЁ0-9]/g, '');
  for (const [key, emoji] of Object.entries(EMOJI_MAP)) {
    if (low.includes(key) && !word.includes(emoji)) return `${word} ${emoji}`;
  }
  return word;
}

export function groupWords(words, maxWords = 3) {
  if (!words || !words.length) return [];
  const limit = Math.max(1, Math.min(8, Number(maxWords) || 3));
  const groups = [];
  let current = [];

  for (const w of words) {
    const text = (w.word || '').trim();
    if (!text) continue;
    if (current.length) {
      const prev = current[current.length - 1];
      const gap = w.start - prev.end;
      const charLen = current.reduce((acc, item) => acc + item.word.length + 1, 0) + text.length;
      const endsSentence = /[.!?…]$/.test(prev.word.trim());
      if (
        current.length >= limit ||
        gap > 0.45 ||
        endsSentence ||
        (current.length >= 2 && charLen > 28)
      ) {
        groups.push(current);
        current = [];
      }
    }
    current.push(w);
  }
  if (current.length) groups.push(current);
  return groups;
}

export function renderLiveSubtitles(overlayEl, previewEl, words, currentTime, style) {
  if (!overlayEl || !previewEl) return -1;

  const presetYMap = { top: 0.16, center: 0.5, bottom: 0.82, custom: style.y_pct ?? 0.82 };
  const previewW = previewEl.clientWidth || 360;
  const previewH = previewEl.clientHeight || 640;

  const groups = groupWords(words, style.words_per_group);
  let activeGroup = null;
  let activeGroupIndex = -1;
  let activeIndex = -1;

  for (let gIdx = 0; gIdx < groups.length; gIdx++) {
    const grp = groups[gIdx];
    const gStart = grp[0].start;
    const gEnd = grp[grp.length - 1].end + 0.12;
    if (currentTime >= gStart && currentTime <= gEnd) {
      activeGroup = grp;
      activeGroupIndex = gIdx;
      for (let i = 0; i < grp.length; i++) {
        const wStart = grp[i].start;
        const nextStart = i + 1 < grp.length ? grp[i + 1].start : grp[i].end + 0.12;
        if (currentTime >= wStart && currentTime <= Math.max(grp[i].end, nextStart)) {
          activeIndex = i;
          break;
        }
      }
      if (activeIndex === -1) activeIndex = grp.length - 1;
      break;
    }
  }

  overlayEl.dataset.groupIndex = String(activeGroupIndex);

  if (!activeGroup) {
    overlayEl.innerHTML = '';
    overlayEl.classList.add('hidden');
    return -1;
  }

  overlayEl.classList.remove('hidden');
  const ov = (style.segment_overrides || []).find((o) => o.group_index === activeGroupIndex);
  const xPct = ov ? ov.x_pct : (style.x_pct ?? 0.5);
  const yPct = ov ? ov.y_pct : (style.position === 'custom' ? (style.y_pct ?? 0.82) : (presetYMap[style.position] ?? 0.82));
  const rot = ov ? ov.rotation : (style.rotation ?? 0);
  let baseFont = ov && ov.font_size ? ov.font_size : (style.font_size || 68);

  const boxWidthPct = style.box_width_pct ?? 0.86;
  const boxPx1080 = Math.max(320, 1080 * boxWidthPct);
  const phraseLen = activeGroup.reduce((s, item) => s + item.word.trim().length + 1, 0);
  if (style.auto_fit && phraseLen > 0) {
    const estW = phraseLen * baseFont * 0.56;
    if (estW > boxPx1080 * 1.9) {
      baseFont = Math.max(22, Math.round(baseFont * (boxPx1080 * 1.85 / estW)));
    }
  }

  const vp = style.viral_preset || 'default';
  const fontFamily = vp === 'mrbeast' ? 'Impact' : (vp === 'hormozi' ? 'Montserrat ExtraBold' : style.font_name);
  const isWide = previewEl.classList.contains('aspect-16-9') || previewEl.classList.contains('aspect-239-1');
  const designBaseH = isWide ? 1080 : 1920;
  const scaledBase = isWide ? Math.max(24, Math.round(baseFont * (1080 / 1920) * 1.25)) : baseFont;
  const scaledPx = Math.max(11, Math.round((scaledBase / designBaseH) * previewH));

  overlayEl.className = `subtitle-overlay draggable-overlay preset-${vp}`;
  overlayEl.style.left = `${(xPct * 100).toFixed(2)}%`;
  overlayEl.style.top = `${(yPct * 100).toFixed(2)}%`;
  overlayEl.style.width = `${(boxWidthPct * 100).toFixed(1)}%`;
  overlayEl.style.transform = `translate(-50%, -50%) rotate(${rot}deg)`;
  overlayEl.style.fontFamily = `"${fontFamily}", "Arial Black", sans-serif`;
  overlayEl.style.fontSize = `${scaledPx}px`;
  overlayEl.style.letterSpacing = `${Number(style.letter_spacing || 0)}px`;
  overlayEl.style.maxWidth = `${previewW * 0.96}px`;

  const forceUpper = vp === 'hormozi' || vp === 'mrbeast';
  const wordsHtml = activeGroup
    .map((w, idx) => {
      let text = w.word.trim();
      if (forceUpper) text = text.toUpperCase();
      if (style.auto_emoji) text = maybeAddEmoji(text);
      const isActive = idx === activeIndex;
      const cls = isActive
        ? `sub-word active color-${style.highlight_color} ${style.pop_animation || vp === 'pop_bounce' ? 'pop' : ''}`
        : 'sub-word';
      const safe = text
        .replace(/&/g, '&amp;')
        .replace(/</g, '&lt;')
        .replace(/>/g, '&gt;');
      return `<span class="${cls}">${safe}</span>`;
    })
    .join(' ');

  overlayEl.innerHTML = `${wordsHtml}<span class="overlay-resize-handle" data-resize-target="subtitle" title="Потяните для масштаба"></span>`;
  return activeGroupIndex;
}

function fmtTimestamp(sec) {
  const m = Math.floor(sec / 60);
  const s = (sec % 60).toFixed(1).padStart(4, '0');
  return `${String(m).padStart(2, '0')}:${s}`;
}

export function renderWordsEditor(containerEl, countEl, words, activeClip, showAll, onSeek, onEdit) {
  if (!containerEl) return;
  const visibleEntries = [];
  words.forEach((w, idx) => {
    if (showAll || !activeClip || (w.end >= activeClip.start && w.start <= activeClip.end)) {
      visibleEntries.push({ wordObj: w, index: idx });
    }
  });

  if (countEl) {
    countEl.textContent = `${visibleEntries.length} слов`;
  }

  containerEl.innerHTML = '';
  if (!visibleEntries.length) {
    containerEl.innerHTML = '<div class="muted-small">Нет распознанных слов в этом диапазоне.</div>';
    return;
  }

  const frag = document.createDocumentFragment();
  for (const { wordObj, index } of visibleEntries) {
    const row = document.createElement('div');
    row.className = 'word-row';
    row.dataset.index = String(index);

    const btnTime = document.createElement('button');
    btnTime.type = 'button';
    btnTime.className = 'word-time';
    btnTime.textContent = fmtTimestamp(wordObj.start);
    btnTime.title = 'Перейти к слову';
    btnTime.addEventListener('click', () => onSeek(wordObj.start));

    const inp = document.createElement('input');
    inp.type = 'text';
    inp.className = 'word-input';
    inp.value = wordObj.word;
    inp.addEventListener('input', (e) => {
      onEdit(index, e.target.value);
    });

    row.appendChild(btnTime);
    row.appendChild(inp);
    frag.appendChild(row);
  }
  containerEl.appendChild(frag);
}
