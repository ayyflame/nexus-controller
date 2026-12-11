// XInput input (GameSir G7 Pro 8K): the polling-mode setting with the
// XInput slots (Settings › Devices) and the polling measurements
// (Performance). Read-only apart from the polling mode.

import { useState } from "react";
import { Panel, Segmented } from "./controller/widgets";
import { useEngine } from "../hooks/useEngine";
import { engineApi, errorMessage } from "../lib/engine";
import { INDEX_CONFLICT_NOTE, POLLING_MODES, inSlotMask, pollingRows, slotText } from "../lib/xinput";
import type { DeviceSnapshot, XInputPollingMode } from "../types/engine";

export function XInputCard() {
  const { status, connection } = useEngine();
  const [error, setError] = useState<string | null>(null);
  const x = status?.xinput;
  if (!x) return null;
  const set = (mode: XInputPollingMode) => {
    setError(null);
    engineApi.setXInputPolling(mode).catch((e: unknown) => setError(errorMessage(e)));
  };
  return (
    <div className="card">
      <h2>GameSir controllers (XInput)</h2>
      <p className="muted small">
        A GameSir G7 Pro 8K is read through Windows' XInput, wired or with its 2.4 GHz dongle (not Bluetooth). NEXUS polls it on a timer;
        the measured rate is on the Performance page. A faster mode uses more CPU, and Windows timers rarely wake more often than every 0.5 ms,
        so the achieved rate is far below the controller's 8,000 Hz.
      </p>
      <div className="kv-row">
        <span className="muted">Polling</span>
        <span className="kv-value">
          <Segmented label="XInput polling mode" value={x.pollingMode}
            options={POLLING_MODES}
            onChange={(m) => { if (connection.kind === "ready") set(m); }} />
        </span>
      </div>
      {error && <div className="notice error small">{error}</div>}
      {x.slots.length === 0
        ? <p className="muted small">XInput isn't available here (Windows only).</p>
        : (
          <div className="hid-list">
            {x.slots.map((s) => {
              const t = slotText(s.status);
              const conflict = inSlotMask(x.indexConflictMask ?? 0, s.slot);
              return (
                <div key={s.slot} className="kv-row" data-tip={conflict ? INDEX_CONFLICT_NOTE : undefined}>
                  <span className="muted">Player {s.slot + 1}</span>
                  <span className={`kv-value small${t.tone === "warn" ? " warn-text" : ""}`}>
                    {t.text}{conflict && <span className="warn-text"> · NEXUS's player-slot report ignored here</span>}
                  </span>
                </div>
              );
            })}
          </div>
        )}
      <p className="settings-note">
        NEXUS never reads its own virtual Xbox 360 controller: only GameSir controllers (USB vendor 3537) are read at all, and
        NEXUS's virtual controller always identifies as an Xbox 360 controller. The player slot Windows' Xbox driver reports for
        it is used as an extra check, but never to stop reading a GameSir.
      </p>
    </div>
  );
}

export function XInputPollingPanel({ device }: { device: DeviceSnapshot }) {
  const d = device.xinputPolling;
  if (device.device.model !== "gameSirG7Pro8K") return null;
  return (
    <Panel title="XInput polling (GameSir)" aside={<span className="badge tone-neutral">Measured</span>}>
      <p className="muted small perf-lead">
        NEXUS reads the controller's state from XInput on a timer and passes on every change. These are NEXUS's own measurements,
        updated every half second; they don't include the controller, its dongle or the game.
      </p>
      {d ? (
        <div className="perf-rows">
          {pollingRows(d).map((r) => (
            <div key={r.label} className="kv-row" data-tip={r.tip}>
              <span className="muted">{r.label}</span>
              <span className="mono">{r.value}</span>
            </div>
          ))}
        </div>
      ) : <p className="muted small">No measurements yet.</p>}
    </Panel>
  );
}
