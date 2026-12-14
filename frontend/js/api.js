/** HTTP and SSE API client for ShortCut Studio. */

async function _parseJson(res, fallbackErr) {
  const text = await res.text();
  let data = {};
  try {
    data = text ? JSON.parse(text) : {};
  } catch {
    if (!res.ok) {
      throw new Error(`${fallbackErr} (HTTP ${res.status}): ${text.slice(0, 140)}`);
    }
    throw new Error(`Некорректный ответ сервера: ${text.slice(0, 140)}`);
  }
  if (!res.ok) {
    throw new Error(data.detail || `${fallbackErr} (HTTP ${res.status})`);
  }
  return data;
}

export async function getHealth() {
  const res = await fetch('/api/health');
  if (!res.ok) throw new Error('Не удалось проверить состояние сервера');
  return res.json();
}

export async function uploadVideo(file) {
  const fd = new FormData();
  fd.append('file', file);
  const res = await fetch('/api/upload', { method: 'POST', body: fd });
  return _parseJson(res, 'Ошибка загрузки видео');
}

export async function pickLocalVideo() {
  const res = await fetch('/api/pick-local', { method: 'POST' });
  return _parseJson(res, 'Ошибка выбора файла с диска');
}

export async function openLocalVideo(path) {
  const res = await fetch('/api/open-local', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify({ path }),
  });
  return _parseJson(res, 'Ошибка открытия файла');
}

export async function uploadMusic(file) {
  const fd = new FormData();
  fd.append('file', file);
  const res = await fetch('/api/upload-music', { method: 'POST', body: fd });
  return _parseJson(res, 'Ошибка загрузки аудио');
}

export async function uploadLut(file) {
  const fd = new FormData();
  fd.append('file', file);
  const res = await fetch('/api/upload-lut', { method: 'POST', body: fd });
  return _parseJson(res, 'Ошибка загрузки .cube LUT');
}

export async function getWaveform(projectId, bins = 500) {
  const res = await fetch(`/api/projects/${encodeURIComponent(projectId)}/waveform?bins=${bins}`);
  return _parseJson(res, 'Ошибка загрузки waveform');
}

export async function analyzeHook(payload) {
  const res = await fetch('/api/analyze-hook', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(payload),
  });
  return _parseJson(res, 'Ошибка анализа хука');
}

export async function previewStreamerSwitches(payload) {
  const res = await fetch('/api/preview-streamer-switches', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(payload),
  });
  return _parseJson(res, 'Ошибка анализа пауз и переходов на вебку');
}

export async function getSfxList() {
  const res = await fetch('/api/sfx');
  return _parseJson(res, 'Ошибка загрузки списка SFX');
}

export async function getMusicBeats(musicId) {
  const res = await fetch(`/api/music/${encodeURIComponent(musicId)}/beats`);
  return _parseJson(res, 'Ошибка анализа битов музыки');
}

export async function startAnalyze(payload) {
  const res = await fetch('/api/analyze', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(payload),
  });
  const data = await res.json();
  if (!res.ok) throw new Error(data.detail || 'Ошибка запуска анализа');
  return data.job_id;
}

export async function startTranscribe(payload) {
  const res = await fetch('/api/transcribe', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(payload),
  });
  const data = await res.json();
  if (!res.ok) throw new Error(data.detail || 'Ошибка запуска распознавания речи');
  return data.job_id;
}

export async function startRender(payload) {
  const res = await fetch('/api/render', {
    method: 'POST',
    headers: { 'Content-Type': 'application/json' },
    body: JSON.stringify(payload),
  });
  const data = await res.json();
  if (!res.ok) throw new Error(data.detail || 'Ошибка запуска рендера');
  return data.job_id;
}

export async function openOutputFolder() {
  const res = await fetch('/api/open-output', { method: 'POST' });
  return _parseJson(res, 'Не удалось открыть папку output');
}

export function subscribeJobEvents(jobId, onProgress) {
  return new Promise((resolve, reject) => {
    const es = new EventSource(`/api/jobs/${jobId}/events`);
    es.onmessage = (evt) => {
      try {
        const data = JSON.parse(evt.data);
        onProgress(data);
        if (data.status === 'done') {
          es.close();
          resolve(data.result);
        } else if (data.status === 'error') {
          es.close();
          reject(new Error(data.error || data.message || 'Ошибка задачи'));
        }
      } catch (err) {
        es.close();
        reject(err);
      }
    };
    es.onerror = async () => {
      es.close();
      try {
        const snapRes = await fetch(`/api/jobs/${jobId}`);
        const snap = await snapRes.json();
        onProgress(snap);
        if (snap.status === 'done') return resolve(snap.result);
        if (snap.status === 'error') return reject(new Error(snap.error || 'Ошибка задачи'));
      } catch (_) {
        // Ignore fallback error
      }
      reject(new Error('Потеряно соединение SSE с сервером'));
    };
  });
}
