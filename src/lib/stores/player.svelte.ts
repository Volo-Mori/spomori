import { listen } from "@tauri-apps/api/event";
import { api, formatIpcError } from "../ipc";
import type {
  DspPreset,
  DspStudioConfig,
  EqConfig,
  EqPreset,
  PlaybackSnapshot,
  PlayerCommand,
  QueueView,
} from "../types";
import { pushToast } from "./ui.svelte";

const defaultEq: EqConfig = {
  enabled: false,
  preset: "flat",
  bandsDb: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
  autoPreamp: true,
  manualPreampDb: 0,
};

const defaultDsp: DspStudioConfig = {
  preset: "normal",
  speed: 1.0,
  pitchSemitones: 0,
  tapeLinked: true,
  reverbWet: 0,
  reverbRoomSize: 0.65,
};

export const player = $state<{
  snapshot: PlaybackSnapshot;
  queue: QueueView;
  initialized: boolean;
}>({
  snapshot: {
    status: "stopped",
    currentTrack: null,
    contextUri: null,
    positionMs: 0,
    durationMs: 0,
    bufferedMs: 0,
    volume: 0.85,
    muted: false,
    shuffle: false,
    repeatMode: "off",
    crossfadeSecs: 0,
    replaygainEnabled: true,
    eq: defaultEq,
    dsp: defaultDsp,
    loopAMs: null,
    loopBMs: null,
    sleepTimerActive: false,
    sleepTimerEndOfTrack: false,
    sleepTimerRemainingMs: null,
    activeQueueId: "default",
    queueIndex: 0,
    queueLen: 0,
    audioCodec: null,
    playbackGen: 0,
  },
  queue: { entries: [], tracks: {}, currentIndex: 0, workspaces: [], activeQueueId: "default" },
  initialized: false,
});

export async function initPlayerStore() {
  if (player.initialized) return;
  player.initialized = true;
  try {
    player.snapshot = await api.getPlaybackSnapshot();
    player.queue = await api.getQueueTracks();
  } catch {}

  await listen<{
    positionMs: number;
    durationMs: number;
    bufferedMs: number;
    isPlaying: boolean;
    playbackGen?: number;
    trackUri?: string;
  }>("spomori://player-tick", (e) => {
    const p = e.payload;
    const curGen = player.snapshot.playbackGen ?? 0;
    const curUri = player.snapshot.currentTrack?.uri ?? "";
    // HARD DROP GUARD: mathematically reject stale ticks from previous track/generation
    if (typeof p.playbackGen === "number" && p.playbackGen < curGen) return;
    if (p.trackUri && curUri && p.trackUri !== curUri) return;
    const dur = p.durationMs > 0 ? p.durationMs : player.snapshot.durationMs;
    player.snapshot.positionMs = dur > 0 ? Math.min(p.positionMs, dur) : p.positionMs;
    if (p.durationMs > 0) player.snapshot.durationMs = p.durationMs;
    player.snapshot.bufferedMs = p.bufferedMs;
  });

  await listen<PlaybackSnapshot>("spomori://player-state", (e) => {
    const incomingGen = e.payload.playbackGen ?? 0;
    const curGen = player.snapshot.playbackGen ?? 0;
    if (incomingGen > 0 && incomingGen < curGen) return;
    const prevUri = player.snapshot.currentTrack?.uri ?? "";
    const nextUri = e.payload.currentTrack?.uri ?? "";
    player.snapshot = e.payload;
    // Ensure instant zero-desync UI when switching tracks
    if (nextUri !== prevUri && e.payload.status === "buffering") {
      player.snapshot.positionMs = 0;
    }
  });

  await listen("spomori://queue-updated", async () => {
    try {
      player.queue = await api.getQueueTracks();
    } catch {}
  });
}

export async function sendCmd(cmd: PlayerCommand) {
  // Optimistically clear stale position on track switch so previous track's timestamp/lyrics never flash
  if (cmd.type === "next" || cmd.type === "previous" || cmd.type === "playTrack" || cmd.type === "playContext") {
    player.snapshot.positionMs = 0;
  } else if (cmd.type === "seek") {
    player.snapshot.positionMs = cmd.positionMs;
  }
  try {
    await api.dispatch(cmd);
  } catch (e: unknown) {
    const msg = formatIpcError(e, "Playback command failed");
    console.error("[spomori:playback]", cmd.type, e);
    pushToast(msg, "error");
  }
}

export async function applyPreset(preset: EqPreset) {
  try {
    player.snapshot.eq = await api.applyEqPreset(preset);
  } catch (e: unknown) {
    const msg = formatIpcError(e, "Failed to apply EQ preset");
    console.error("[spomori:eq]", e);
    pushToast(msg, "error");
  }
}

export async function updateEq(config: EqConfig) {
  try {
    player.snapshot.eq = await api.setEqConfig(config);
  } catch (e: unknown) {
    const msg = formatIpcError(e, "Failed to update EQ");
    console.error("[spomori:eq]", e);
    pushToast(msg, "error");
  }
}

export async function updateDsp(config: DspStudioConfig) {
  try {
    player.snapshot.dsp = await api.setDspConfig(config);
  } catch (e: unknown) {
    const msg = formatIpcError(e, "Failed to update DSP");
    console.error("[spomori:dsp]", e);
    pushToast(msg, "error");
  }
}

export async function applyStudioPreset(preset: DspPreset) {
  try {
    const [dsp, eq] = await api.applyDspPreset(preset);
    player.snapshot.dsp = dsp;
    player.snapshot.eq = eq;
  } catch (e: unknown) {
    const msg = formatIpcError(e, "Failed to apply DSP preset");
    console.error("[spomori:dsp]", e);
    pushToast(msg, "error");
  }
}
