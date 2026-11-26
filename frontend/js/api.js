/** HTTP and SSE API client for ShortCut Studio. */

export async function getHealth() {
  const res = await fetch('/api/health');
  if (!res.ok) throw new Error('Не удалось проверить состояние сервера');
  return res.json();
}

export async function uploadVideo(file) {
  const fd = new FormData();
  fd.append('file', file);
  const res = await fetch('/api/upload', { method: 'POST', body: fd });
  const data = await res.json();
  if (!res.ok) throw new Error(data.detail || 'Ошибка загрузки видео');
  return data;
}

export async function uploadMusic(file) {
  const fd = new FormData();
  fd.append('file', file);
  const res = await fetch('/api/upload-music', { method: 'POST', body: fd });
  const data = await res.json();
  if (!res.ok) throw new Error(data.detail || 'Ошибка загрузки аудио');
  return data;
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
  await fetch('/api/open-output', { method: 'POST' });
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
