// Estado compartido de sesiones SSH (conexiones, pestañas de terminal, transferencias y redirecciones).
// Lo alimentan las vistas T5 y App.svelte (T4), que debe pasar los AppEvent no-prompt a handleAppEvent.
import type { AppEvent, ConnId, ForwardStatus, JobId, SftpId, TermId } from "./types";

export interface ConnInfo {
  id: ConnId;
  host: string;
  sftp: SftpId | null;
  /** Host FTP: solo ficheros, sin redirecciones ni órdenes. */
  ftp: boolean;
}

export interface TermTab {
  id: TermId;
  label: string;
}

export type JobStatus = "queued" | "running" | "retrying" | "done" | "failed" | "cancelled";

export interface Job {
  sftp: SftpId;
  id: JobId;
  file: string;
  done: number;
  total: number | null;
  status: JobStatus;
  error: string | null;
  /** Bytes por segundo: reciente mientras copia, media del trabajo al terminar. */
  speed: number | null;
  startedAt: number;
  /** Ventana de medida en curso: desde cuándo y cuántos bytes. */
  winAt: number;
  winBytes: number;
  /** Ficheros de una carpeta que van a la vez; se muestra uno (`file`) y la velocidad suma todos. */
  copying: Record<string, { done: number; total: number | null }>;
}

const WINDOW_MS = 500;
const noSpeed = () => ({ speed: null, startedAt: 0, winAt: 0, winBytes: 0, copying: {} });

export const sessions = $state({
  conns: [] as ConnInfo[],
  terms: [] as TermTab[],
  jobs: [] as Job[],
  forwards: {} as Record<number, ForwardStatus[]>,
});

export function addConn(id: ConnId, host: string, ftp = false): void {
  if (!sessions.conns.some((c) => c.id === id)) sessions.conns.push({ id, host, sftp: null, ftp });
}

/** Conexiones que admiten redirecciones y órdenes. */
export const sshConns = () => sessions.conns.filter((c) => !c.ftp);

export function setConnSftp(conn: ConnId, sftp: SftpId): void {
  const c = sessions.conns.find((x) => x.id === conn);
  if (c) c.sftp = sftp;
}

/** SFTP cerrado sobre una conexión que sigue viva: se olvida su sesión y los trabajos sin terminar. */
export function dropConnSftp(conn: ConnId): void {
  const c = sessions.conns.find((x) => x.id === conn);
  if (!c || c.sftp === null) return;
  const sftp = c.sftp;
  sessions.jobs = sessions.jobs.filter((j) => j.sftp !== sftp || !["queued", "running", "retrying"].includes(j.status));
  c.sftp = null;
}

export function removeConn(conn: ConnId): void {
  sessions.conns = sessions.conns.filter((c) => c.id !== conn);
  delete sessions.forwards[conn];
}

export function addTerm(tab: TermTab): void {
  if (!sessions.terms.some((t) => t.id === tab.id)) sessions.terms.push(tab);
}

export function removeTerm(id: TermId): void {
  sessions.terms = sessions.terms.filter((t) => t.id !== id);
}

/** Registra jobs recién encolados como "queued" para que la cola los muestre al instante. */
export function queueJobs(sftp: SftpId, ids: JobId[], files: string[]): void {
  ids.forEach((id, i) => {
    sessions.jobs.push({ sftp, id, file: files[i] ?? "", done: 0, total: null, status: "queued", error: null, ...noSpeed() });
  });
}

export function clearFinishedJobs(): void {
  sessions.jobs = sessions.jobs.filter((j) => j.status === "queued" || j.status === "running" || j.status === "retrying");
}

function upsertJob(sftp: SftpId, id: JobId): Job {
  let job = sessions.jobs.find((j) => j.sftp === sftp && j.id === id);
  if (!job) {
    job = { sftp, id, file: "", done: 0, total: null, status: "queued", error: null, ...noSpeed() };
    sessions.jobs.push(job);
  }
  return job;
}

/** La fila enseña un fichero hasta que termina; entonces pasa a otro de los que van a la vez. */
function showFile(j: Job, file: string): void {
  if (j.file !== file && j.copying[j.file]) return;
  j.file = file;
  j.done = j.copying[file].done;
  j.total = j.copying[file].total;
}

export function handleAppEvent(e: AppEvent): void {
  if (e.type === "transfer") {
    const j = upsertJob(e.sftp, e.ev.id);
    const ev = e.ev;
    const now = Date.now();
    switch (ev.type) {
      case "started":
        j.status = "running";
        // Lo que ya estaba en el destino no cuenta como velocidad.
        j.copying[ev.file] = { done: ev.offset, total: ev.total };
        showFile(j, ev.file);
        // Una carpeta avisa con cada fichero: la medida sigue siendo la del trabajo entero.
        if (!j.startedAt) j.startedAt = j.winAt = now;
        break;
      case "progress": {
        j.status = "running";
        const f = j.copying[ev.file];
        if (!f) break; // Aviso final repetido de un fichero ya completo.
        j.winBytes += Math.max(0, ev.done - f.done);
        f.done = ev.done;
        showFile(j, ev.file);
        if (f.total !== null && f.done >= f.total) delete j.copying[ev.file];
        if (now - j.winAt >= WINDOW_MS) {
          const rate = (j.winBytes * 1000) / (now - j.winAt);
          j.speed = j.speed === null ? rate : (j.speed + rate) / 2;
          j.winAt = now;
          j.winBytes = 0;
        }
        break;
      }
      case "retrying":
        j.status = "retrying";
        j.error = ev.error;
        break;
      case "finished":
        j.status = "done";
        j.done = ev.bytes;
        j.total = ev.bytes;
        j.speed = ev.bytes > 0 && j.startedAt ? (ev.bytes * 1000) / Math.max(1, now - j.startedAt) : null;
        break;
      case "failed":
        j.status = "failed";
        j.error = ev.error;
        break;
      case "cancelled":
        j.status = "cancelled";
        break;
    }
  } else if (e.type === "forward") {
    const list = sessions.forwards[e.conn] ?? [];
    const i = list.findIndex((f) => f.id === e.status.id);
    if (i >= 0) list[i] = e.status;
    else list.push(e.status);
    sessions.forwards[e.conn] = list;
  } else if (e.type === "connClosed") {
    removeConn(e.conn);
  }
}
