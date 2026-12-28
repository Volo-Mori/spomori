import { listen } from "@tauri-apps/api/event";
import { api } from "../ipc";
import type { EqConfig, EqPreset, PlaybackSnapshot, PlayerCommand, QueueView } from "../types";
import { pushToast } from "./ui.svelte";

const defaultEq: EqConfig = {
  enabled: false,
  preset: "flat",
  bandsDb: [0, 0, 0, 0, 0, 0, 0, 0, 0, 0],
  autoPreamp: true,
  manualPreampDb: 0,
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
    queueIndex: 0,
    queueLen: 0,
    audioCodec: null,
  },
  queue: { entries: [], tracks: {}, currentIndex: 0 },
  initialized: false,
});

export async function initPlayerStore() {
  if (player.initialized) return;
  player.initialized = true;
  try {
    player.snapshot = await api.getPlaybackSnapshot();
    player.queue = await api.getQueueTracks();
  } catch {}

  await listen<{ positionMs: number; durationMs: number; bufferedMs: number; isPlaying: boolean }>(
    "spomori://player-tick",
    (e) => {
      player.snapshot.positionMs = e.payload.positionMs;
      if (e.payload.durationMs > 0) player.snapshot.durationMs = e.payload.durationMs;
      player.snapshot.bufferedMs = e.payload.bufferedMs;
    }
  );

  await listen<PlaybackSnapshot>("spomori://player-state", (e) => {
    player.snapshot = e.payload;
  });

  await listen("spomori://queue-updated", async () => {
    try {
      player.queue = await api.getQueueTracks();
    } catch {}
  });
}

export async function sendCmd(cmd: PlayerCommand) {
  try {
    await api.dispatch(cmd);
  } catch (e: any) {
    pushToast(e?.message ?? "Playback command failed", "error");
  }
}

export async function applyPreset(preset: EqPreset) {
  try {
    player.snapshot.eq = await api.applyEqPreset(preset);
  } catch (e: any) {
    pushToast(e?.message ?? "Failed to apply EQ preset", "error");
  }
}

export async function updateEq(config: EqConfig) {
  try {
    player.snapshot.eq = await api.setEqConfig(config);
  } catch (e: any) {
    pushToast(e?.message ?? "Failed to update EQ", "error");
  }
}
