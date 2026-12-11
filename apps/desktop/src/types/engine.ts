// TypeScript mirror of the Rust types serialised over Tauri IPC.
// Source of truth: crates/controller-core, crates/engine, crates/virtual-controller,
// crates/telemetry, crates/profile-manager, apps/desktop/src-tauri/src/commands.rs.
// The JSON shape of DeviceEvent is pinned by a Rust test
// (controller-core: device_event_json_shape_matches_frontend_contract).

export type ConnectionType = "usb" | "bluetooth" | "unknown";
/** gameSirG7Pro8K: read through XInput (see docs/gamesir-g7-pro-8k.md). */
export type ControllerModel = "dualSense" | "dualSenseEdge" | "dualShock4" | "gameSirG7Pro8K";
export type DeviceOrigin = "physical" | "virtual" | "unknown";
export type VirtualOutputKind = "disabled" | "xbox360" | "dualShock4";

export interface ConnectedDevice {
  id: string;
  model: ControllerModel;
  connection: ConnectionType;
  origin: DeviceOrigin;
  vendorId: number;
  productId: number;
  productName: string | null;
  serialNumber: string | null;
}

export interface StickState { x: number; y: number; rawX: number; rawY: number }
export interface TriggerState { value: number; raw: number; digital: boolean }
export type DpadDirection =
  | "neutral" | "up" | "upRight" | "right" | "downRight"
  | "down" | "downLeft" | "left" | "upLeft";

export interface Buttons {
  south: boolean; east: boolean; west: boolean; north: boolean;
  leftShoulder: boolean; rightShoulder: boolean;
  leftStick: boolean; rightStick: boolean;
  start: boolean; select: boolean; home: boolean; touchpad: boolean; mute: boolean;
}

export interface TouchPoint { active: boolean; id: number; x: number; y: number }
export interface TouchpadState { points: [TouchPoint, TouchPoint]; width: number; height: number }
export interface MotionState { gyroRaw: [number, number, number]; accelRaw: [number, number, number]; sensorTimestamp: number }
export type BatteryStatus = "discharging" | "charging" | "full" | "error" | "unknown";
export interface BatteryState { percent: number; status: BatteryStatus }
export type ReportFormat = "unknown" | "dualSenseUsb" | "dualSenseBluetooth" | "dualSenseBluetoothBasic" | "dualShock4Usb" | "xInput";

export interface ControllerState {
  leftStick: StickState;
  rightStick: StickState;
  leftTrigger: TriggerState;
  rightTrigger: TriggerState;
  dpad: DpadDirection;
  buttons: Buttons;
  touchpad: TouchpadState | null;
  motion: MotionState | null;
  battery: BatteryState | null;
  sequence: number | null;
  format: ReportFormat;
}

export type BackendStatus =
  | { state: "ready"; version: string | null }
  | { state: "unavailable"; reason: string };

export interface OutputStatus {
  requested: VirtualOutputKind;
  active: VirtualOutputKind | null;
  backend: string;
  backendStatus: BackendStatus;
  lastError: string | null;
  /**
   * Player slot of the virtual controller (0 = player 1) as ViGEmBus reports it: the player light Windows' Xbox driver lit,
   * not a slot XInput confirms. Null if not reported, or if XInput contradicts it (see DeviceSnapshot.outputSlotConflict).
   */
  playerIndex: number | null;
  /** The virtual controller failed and NEXUS is creating it again. */
  retrying: boolean;
}

export interface DeviceSnapshot {
  device: ConnectedDevice;
  connectedAtMs: number;
  /** Physical input exactly as read from the controller. */
  input: ControllerState | null;
  /** What games would receive: input after processing and macros. */
  processed: ControllerState | null;
  /** IDs of macros playing on this controller right now. */
  playingMacros: string[];
  /** What each active macro is doing on this controller (updated on change). */
  macroRuns?: MacroRun[];
  /** Index in the profile's layers of the active shift layer, if any. */
  activeLayer: number | null;
  /** Time NEXUS spends per report (processing, macros, output). */
  pipelineLatency: LatencySummary;
  /** The same time split by stage, in nanoseconds. */
  stageLatency: StageLatency;
  /** Spacing of reports and virtual frames, backlog; absent from older builds. */
  flow?: FlowSummary;
  /** Reports missing per the controller's sequence counter (estimate). */
  sequenceGaps: number;
  /** Queued reports skipped as stale after a slow driver call (only the newest was processed). */
  staleReportsSkipped?: number;
  /** Time between input reports since connect (USB stability). */
  reportIntervals: { intervals: number; minUs: number; meanUs: number; maxUs: number; over8ms: number; over50ms: number };
  outputReportsSent: number;
  lastReportMs: number | null;
  reportRateHz: number;
  totalReports: number;
  parseErrors: number;
  lastParseError: string | null;
  output: OutputStatus;
  /**
   * The player slot ViGEmBus reported for the virtual controller when XInput shows a different controller in that slot: the
   * report is wrong and output.playerIndex is null, so which player games see is unknown.
   */
  outputSlotConflict?: number | null;
  /** XInput (GameSir) controllers only: polling measurements, every 0.5 s. */
  xinputPolling?: XInputPollDiagnostics | null;
}

// ---- XInput input (crates/xinput) ----

export type XInputPollingMode = "automatic" | "standard" | "highPerformance" | "maximum";

/** Time spread in µs (percentiles are 10 µs buckets, upper edge). */
export interface Spread { meanUs: number; p50Us: number; p99Us: number; maxUs: number }

export interface XInputSlotIdentity { vendorId: number; productId: number; revision: number }
export type XInputBatteryKind = "disconnected" | "wired" | "alkaline" | "nimh" | "unknown";
export type XInputBatteryLevel = "empty" | "low" | "medium" | "full";

export interface XInputPollDiagnostics {
  slot: number;
  mode: XInputPollingMode;
  /** Requested wait between polls right now. */
  targetIntervalUs: number;
  /** Automatic mode: the controller counts as in use (fast polling). */
  automaticActive: boolean;
  windowMs: number;
  pollsPerSecond: number;
  /** Measured time between polls (what the Windows timer achieved). */
  pollInterval: Spread;
  /** Time one XInputGetState call took. */
  xinputCall: Spread;
  /** How late each timer wait woke up. */
  timerLate: Spread;
  /** Polls per second whose input differed from the previous poll. */
  changesPerSecond: number;
  /** How fast XInput's packet number moved (driver-specific meaning). */
  packetAdvancePerSecond: number;
  /** Reports handed to NEXUS per second (changes plus 4 ms keep-alives). */
  reportsPerSecond: number;
  totalPolls: number;
  totalChanges: number;
  pollsSkippingPackets: number;
  unmappedButtonBits: number;
  callErrors: number;
  /** Reader thread CPU, % of one core; null where Windows did not say. */
  threadCpuPercent: number | null;
  guideSupported: boolean;
  identity: XInputSlotIdentity | null;
  battery: { kind: XInputBatteryKind; level: XInputBatteryLevel } | null;
}

export type XInputSlotUse =
  | { kind: "empty" }
  | { kind: "nexusVirtual" }
  | { kind: "unidentified" }
  | { kind: "notSupported"; vendorId: number; productId: number }
  | { kind: "used"; vendorId: number; productId: number; description: string | null; physical: boolean }
  | { kind: "error"; code: number };

export interface XInputSlotOverview { slot: number; status: XInputSlotUse }

export interface XInputStatus {
  pollingMode: XInputPollingMode;
  /** The four XInput slots as of the last scan (empty off Windows). */
  slots: XInputSlotOverview[];
  /** Slots ViGEmBus reports for NEXUS's own virtual controllers (bit per slot). Derived from the player LED, so it can be wrong. */
  virtualSlotMask: number;
  /** Reported virtual slots where XInput identifies a controller that can't be NEXUS's (a GameSir, or any ID but 045E:028E), bit per slot. */
  indexConflictMask: number;
}

export interface EngineStatus {
  revision: number;
  hidBackend: string;
  hidAvailable: boolean;
  hotplugActive: boolean;
  enumerationError: string | null;
  requestedOutput: VirtualOutputKind;
  outputBackend: string;
  outputBackendStatus: BackendStatus;
  /** Virtual controller types this build can create once its driver answers.
   * Missing from engine builds older than DualShock 4 output (Xbox 360 only). */
  supportedOutputs?: VirtualOutputKind[];
  devices: DeviceSnapshot[];
  macros: MacroRuntimeStatus;
  drivers: DriverStatus;
  stats: EngineStats;
  gyroCalibrating: boolean;
  /** Absent from engine builds without XInput input. */
  xinput?: XInputStatus;
}

export interface EngineStats { connects: number; disconnects: number; connectionErrors: number }
export interface GyroCalibration { bias: [number, number, number]; samples: number; steady: boolean }

export interface LatencySummary { p50Us: number; p99Us: number; maxUs: number; samples: number; meanUs?: number; p95Us?: number }
export interface StageSummary { p50Ns: number; p99Ns: number; maxNs: number; samples: number; meanNs?: number; p95Ns?: number }
/** How reports and virtual-controller frames flow (see crates/telemetry FlowSummary). */
export interface FlowSummary {
  /** Time between input reports (recent 256). */
  reportGaps: LatencySummary;
  /** Time between frames sent to the virtual controller (recent 256). */
  outputGaps: LatencySummary;
  /** Reports already waiting when NEXUS read them: NEXUS was behind (since connect). */
  queuedReports: number;
  /** Most queued reports in a row. */
  longestBacklog: number;
  /** Frames identical to the previous one (still sent). */
  unchangedOutputs: number;
  outputs: number;
}
/** Driver calls slower than a report interval (4 ms) or a noticeable stall (50 ms), since the controller connected. */
export interface SlowCalls { over4ms: number; over50ms: number; longestNs: number; calls: number }
export interface StageLatency { input: StageSummary; mapping: StageSummary; macros: StageSummary; output: StageSummary; slowOutput?: SlowCalls }

/** One XInput player slot as a game reads it. */
export interface XInputPad { buttons: number; leftTrigger: number; rightTrigger: number; thumbLx: number; thumbLy: number; thumbRx: number; thumbRy: number }
/** Result of reading the virtual Xbox controller back through XInput. */
export type OutputCheck =
  | { state: "noController" }
  | { state: "notXbox"; active: VirtualOutputKind | null }
  | { state: "slotUnknown" }
  | { state: "slotConflict"; slot: number }
  | { state: "unavailable"; reason: string }
  | { state: "missing"; slot: number }
  | { state: "compared"; slot: number; sent: XInputPad; read: XInputPad; differences: string[] };

export type DriverPresence = "installed" | "notInstalled" | "unknown";
export interface DriverStatus { vigembus: DriverPresence; hidhide: DriverPresence }

export interface MacroRuntimeStatus {
  armed: number;
  gamesCanReceive: boolean;
  blockedReason: string | null;
  recording: RecordingStatus | null;
}

export interface RecordingStatus {
  elapsedMs: number;
  presses: number;
  held: MacroButton[];
  limitReached: boolean;
  interrupted: boolean;
}

export type DisconnectReason =
  | { kind: "removed" }
  | { kind: "shutdown" }
  | { kind: "error"; detail: string };

export type DeviceEvent =
  | { type: "connected"; device: ConnectedDevice }
  | { type: "disconnected"; deviceId: string; reason: DisconnectReason }
  | { type: "openFailed"; deviceId: string; error: string; retryInMs: number }
  | { type: "virtualDeviceIgnored"; deviceId: string; model: ControllerModel }
  | { type: "duplicateIgnored"; deviceId: string; existing: string }
  | { type: "enumerationFailed"; error: string };

export type LogLevel = "info" | "warn" | "error";
export interface LogEntry { timestampMs: number; level: LogLevel; category: string; message: string }

export type EngineEvent =
  | { kind: "device"; data: DeviceEvent }
  | { kind: "log"; data: LogEntry };

export interface RawReport { timestampMs: number; deviceId: string; bytes: number[]; parseError: string | null }

export interface Profile {
  id: number;
  name: string;
  virtualOutput: VirtualOutputKind;
  processing: ProcessingConfig;
  games: string[];
  createdAtMs: number;
  updatedAtMs: number;
}

export interface AppInfo {
  version: string;
  /** Short source commit of this build, when built by CI. */
  build: string | null;
  os: string;
  arch: string;
  dataDir: string | null;
  storageWarning: string | null;
  /** Full program path (contains the user name: UI only, never in reports). */
  exePath: string | null;
}

export interface CommandError { message: string; issues?: ValidationIssue[] }

// ---- Macros (crates/macro-engine) ----

export type MacroButton =
  | "south" | "east" | "west" | "north"
  | "leftShoulder" | "rightShoulder" | "leftTrigger" | "rightTrigger"
  | "leftStick" | "rightStick" | "start" | "select" | "home" | "touchpad" | "mute"
  | "dpadUp" | "dpadDown" | "dpadLeft" | "dpadRight";

export type PlaybackMode = "once" | "repeatWhileHeld" | "toggle";

/** tap: press, hold `holdMs`, release, wait. hold: press and keep held
 *  (until a release action or the end). release: let go of held buttons. */
export type StepKind = "tap" | "hold" | "release";

export interface MacroStep {
  id: string;
  buttons: MacroButton[];
  /** Press time of a tap (0 for hold and release actions). */
  holdMs: number;
  delayAfterMs: number;
  /** Absent means "tap" (files from before hold/release existed). */
  kind?: StepKind;
}

export interface Macro {
  id: string;
  name: string;
  description: string;
  enabled: boolean;
  steps: MacroStep[];
  trigger: MacroButton | null;
  mode: PlaybackMode;
  repeatDelayMs: number;
  blockTrigger: boolean;
  /** Hold to activate: the trigger must be held this long first (0 = on press). */
  activationMs: number;
  /** Play Once: how many times the sequence plays per press (absent = 1). */
  repeatCount?: number;
  createdAtMs: number;
  updatedAtMs: number;
}

export interface ValidationIssue { field: string; message: string }

export interface RecordingResult {
  steps: MacroStep[];
  durationMs: number;
  presses: number;
  limitReached: boolean;
}

/** What Windows reported for one HID collection (serial/MAC masked). */
export interface HidDiagnostic {
  path: string;
  vendorId: number;
  productId: number;
  releaseNumber: number;
  usagePage: number;
  usage: number;
  inputReportLen: number;
  outputReportLen: number;
  featureReportLen: number;
  manufacturer: string | null;
  product: string | null;
  serialMasked: string | null;
  instanceId: string | null;
  ancestorInstanceIds: string[];
  identifiedModel: ControllerModel | null;
  connection: ConnectionType | null;
  origin: DeviceOrigin | null;
}

// ---- Processing (crates/input-processing/src/config.rs) ----

export type DeadzoneShape = "radial" | "axial";
export interface CurvePoint { x: number; y: number }
export type ResponseCurve =
  | { type: "linear" }
  | { type: "power"; exponent: number }
  | { type: "custom"; points: CurvePoint[] };

export interface StickConfig {
  deadzone: number;
  outerDeadzone: number;
  antiDeadzone: number;
  sensitivity: number;
  curve: ResponseCurve;
  shape: DeadzoneShape;
  circular: boolean;
  invertX: boolean;
  invertY: boolean;
  sensitivityX: number;
  sensitivityY: number;
  squareOutput: boolean;
  calibration: StickCalibration;
  /** Pressing buttons by pushing this stick in a direction. */
  buttons: StickButtons;
}

/** Which physical stick drives one of the game's sticks. */
export type StickSource = "left" | "right" | "off";
export interface StickRouting { leftOutput: StickSource; rightOutput: StickSource }
export type StickDirections = "eight" | "four";
export interface StickButtons {
  enabled: boolean;
  up: MacroButton | null; down: MacroButton | null; left: MacroButton | null; right: MacroButton | null;
  /** 0.1–0.95 of full travel. */
  thresholdX: number; thresholdY: number;
  /** How far below the threshold before a button releases (0–0.5). */
  hysteresis: number;
  directions: StickDirections;
  /** Keep sending the stick's movement to the game too. */
  passthrough: boolean;
}

export interface StickCalibration { centerX: number; centerY: number; minX: number; maxX: number; minY: number; maxY: number }

export interface TriggerConfig {
  deadzone: number; maxInput: number; outputMin: number; outputMax: number;
  activation: number; curve: number; rawMin: number; rawMax: number;
}

export interface ComboRule { buttons: MacroButton[]; sends: MacroButton[]; hideInputs: boolean }
export interface RemapRule { from: MacroButton; to: MacroButton | null; also?: MacroButton[] }

export type LayerMode = "hold" | "toggle";
export interface MappingLayer { name: string; activator: MacroButton; mode: LayerMode; remap: RemapRule[] }

export type GyroActivation = "always" | "whileHeld" | "toggle";
export interface GyroConfig {
  enabled: boolean; activation: GyroActivation; button: MacroButton | null; suppressButton: boolean;
  fullScaleDps: number; sensitivityX: number; sensitivityY: number; invertX: boolean; invertY: boolean;
  smoothing: number; thresholdDps: number; horizontalAxis: "yaw" | "roll"; bias: [number, number, number];
}

export type TouchLayout = "whole" | "leftRight" | "quadrants";
export interface TouchpadConfig {
  layout: TouchLayout; zones: [MacroButton | null, MacroButton | null, MacroButton | null, MacroButton | null];
  swipesEnabled: boolean; swipeDistance: number; swipeMaxMs: number;
  swipeUp: MacroButton | null; swipeDown: MacroButton | null; swipeLeft: MacroButton | null; swipeRight: MacroButton | null;
  swipePressMs: number;
}

export interface FeedbackConfig {
  lightbarEnabled: boolean; color: [number, number, number]; brightness: number;
  connectionColors: boolean; usbColor: [number, number, number]; bluetoothColor: [number, number, number];
  playerLedsEnabled: boolean; playerLeds: number; playerLedBrightness: number; rumbleIntensity: number;
}

export interface ConfigConflict { message: string }

export interface ProfileTemplate { id: string; name: string; description: string }
export interface ExportResult { path: string | null; json: string }
export type ImportMode = "add" | "replace";
export interface ImportPreview { profiles: string[]; macros: string[]; renamed: string[]; exportedAtMs: number; appVersion: string }
export interface ImportReport { profilesAdded: number; macrosAdded: number; renamed: string[]; disabledForConflicts: string[] }

export interface ProcessingConfig {
  leftStick: StickConfig;
  rightStick: StickConfig;
  /** Which physical stick the game receives as its left and right stick. */
  stickRouting: StickRouting;
  leftTrigger: TriggerConfig;
  rightTrigger: TriggerConfig;
  remap: RemapRule[];
  layers: MappingLayer[];
  /** Holding all of `buttons` presses `sends`. */
  combos: ComboRule[];
  gyro: GyroConfig;
  touchpad: TouchpadConfig;
  feedback: FeedbackConfig;
}

// ---- Windows integration --------------------------------------------------

/** What closing and minimising the window do, and whether a sign-in start opens it. */
export interface WindowBehaviour { closeToTray: boolean; minimizeToTray: boolean; startHidden: boolean }
export interface StartupStatus {
  /** Start with Windows can be set here (false outside the Windows app). */
  supported: boolean;
  enabled: boolean;
  /** Switched off in Task Manager › Startup apps. */
  disabledInWindows: boolean;
  error: string | null;
}
export interface WindowsIntegration { behaviour: WindowBehaviour; startWithWindows: StartupStatus }

// ---- Restore points ---------------------------------------------------------

export type RestoreKind = "manual" | "daily" | "beforeRestore" | "beforeUpdate";
export interface RestorePoint { id: string; name: string; kind: RestoreKind; modifiedMs: number; bytes: number }

/** Engine: a macro arming (hold to activate) or running, since `sinceMs` (ms since 1970). */
export interface MacroRun { id: string; state: "arming" | "running"; sinceMs: number }

/** Macro Studio organisation data: pinned macros, profiles each macro is on in. */
export interface MacroMeta { pinned: string[]; profiles: Record<string, number[]> }
