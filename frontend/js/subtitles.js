/** Subtitle grouping, interactive word editor, and live 9:16 preview overlay. */

export function groupWords(words, maxWords = 3) {
  if (!words || !words.length) return [];
  const limit = Math.max(1, Math.min(6, Number(maxWords) || 3));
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
        (current.length >= 2 && charLen > 24)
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
  if (!overlayEl || !previewEl) return;

  overlayEl.classList.remove('pos-bottom', 'pos-center', 'pos-top');
  overlayEl.classList.add(`pos-${style.position || 'bottom'}`);

  const previewH = previewEl.clientHeight || 640;
  const scaledPx = Math.max(12, Math.round((style.font_size / 1920) * previewH));
  overlayEl.style.fontFamily = `"${style.font_name}", "Arial Black", sans-serif`;
  overlayEl.style.fontSize = `${scaledPx}px`;

  const groups = groupWords(words, style.words_per_group);
  let activeGroup = null;
  let activeIndex = -1;

  for (const grp of groups) {
    const gStart = grp[0].start;
    const gEnd = grp[grp.length - 1].end + 0.12;
    if (currentTime >= gStart && currentTime <= gEnd) {
      activeGroup = grp;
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

  if (!activeGroup) {
    overlayEl.innerHTML = '';
    return;
  }

  overlayEl.innerHTML = activeGroup
    .map((w, idx) => {
      const isActive = idx === activeIndex;
      const cls = isActive
        ? `sub-word active color-${style.highlight_color} ${style.pop_animation ? 'pop' : ''}`
        : 'sub-word';
      const safe = w.word
        .replace(/&/g, '&amp;')
        .replace(/</g, '&lt;')
        .replace(/>/g, '&gt;');
      return `<span class="${cls}">${safe}</span>`;
    })
    .join(' ');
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
