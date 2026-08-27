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
