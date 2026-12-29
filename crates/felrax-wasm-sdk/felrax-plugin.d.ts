export declare class FelraxPlugin extends EventTarget {
  static connect(manifest: { id: string; capabilities: string[] }): Promise<FelraxPlugin>;

  readonly sessionId: number;

  subscribe(options: {
    groups?: boolean;
    mapObjects?: boolean;
    network?: boolean;
    presence?: boolean;
    discovery?: boolean;
    includeSnapshot?: boolean;
  }): Promise<unknown>;

  listGroups(): Promise<{ groups: Array<{ id: string; name: string }> }>;

  getUiSnapshot(): Promise<unknown>;
  createMapTask(task: object): Promise<{ task: MapTaskRecord }>;
  getMapTask(id: string): Promise<{ task: MapTaskRecord }>;
  updateMapTask(task: object): Promise<{ task: MapTaskRecord }>;
  removeMapTask(id: string, expectedRevision: number): Promise<unknown>;
  publishMapTask(id: string, groups: string[], expectedRevision: number): Promise<{ task: MapTaskRecord }>;
  listMapTasks(externalReference?: string): Promise<{ tasks: MapTaskRecord[] }>;
  openMapTasks(externalReference?: string, mode?: "browse" | "create" | "selectLocation"): Promise<unknown>;

  sendChatMessage(toUid: string, text: string): Promise<unknown>;
  clearLocalMapObjects(): Promise<unknown>;
  clearNetworkMonitor(): Promise<unknown>;
  refreshManagedPlugins(): Promise<unknown>;
  setManagedPluginEnabled(pluginId: string, enabled: boolean): Promise<unknown>;
  uninstallManagedPlugin(pluginId: string): Promise<unknown>;

  sendNetworkEnvelope(bytes: Uint8Array | number[], source?: string): Promise<Uint8Array>;

  heartbeat(): Promise<unknown>;

  close(): void;
}

export interface MapTaskRecord {
  task: {
    uid: string;
    title: string;
    description: string;
    kind: string;
    status: string;
    assignee: string;
    externalReference: string;
    revision: number;
    ownerUid: string;
    editorUid: string;
    destinationSymbol: string;
    assigneeFeatureUid: string;
    estimatedDurationMinutes: number;
    plannedSpeedMps: number;
    arrivalRadiusMeters: number;
    arrivalDwellSeconds: number;
    autoCompleteOnArrival: boolean;
    arrivedAt: number;
    location?: { position: { lat: number; lon: number } } | { featureUid: string } | null;
  };
  groups: string[];
  ownerPluginId?: string | null;
}
