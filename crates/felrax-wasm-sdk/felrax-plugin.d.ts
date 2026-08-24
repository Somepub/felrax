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

  sendNetworkEnvelope(bytes: Uint8Array | number[], source?: string): Promise<Uint8Array>;

  heartbeat(): Promise<unknown>;

  close(): void;
}
