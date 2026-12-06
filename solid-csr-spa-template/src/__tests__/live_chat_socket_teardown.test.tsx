import { render } from "@solidjs/testing-library";
import { flush } from "solid-js";
import { afterEach, describe, expect, it, vi } from "vitest";
import { LiveChatSocketProvider, useLiveChatSocket } from "../state/live_chat_socket";

/** A browser socket reduced to what the provider touches, recording how it is closed. */
class FakeSocket {
  static readonly CONNECTING = 0;
  static readonly OPEN = 1;
  static readonly CLOSING = 2;
  static readonly CLOSED = 3;
  static readonly instances: FakeSocket[] = [];
  readyState = FakeSocket.CONNECTING;
  protocol = "";
  binaryType = "blob";
  onopen: (() => void) | null = null;
  onclose: (() => void) | null = null;
  onerror: (() => void) | null = null;
  onmessage: ((event: { data: unknown }) => void) | null = null;
  readonly send = vi.fn();
  readonly close = vi.fn();

  constructor() {
    FakeSocket.instances.push(this);
  }

  open(): void {
    this.readyState = FakeSocket.OPEN;
    this.onopen?.();
  }
}

afterEach(() => {
  FakeSocket.instances.length = 0;
  vi.unstubAllGlobals();
});

describe("live chat socket provider", () => {
  it("closes an open connection on teardown without writing its own state", () => {
    vi.stubGlobal("WebSocket", FakeSocket);
    let socket: ReturnType<typeof useLiveChatSocket> | undefined;
    const Probe = () => {
      socket = useLiveChatSocket();
      return null;
    };
    const { unmount } = render(() => (
      <LiveChatSocketProvider>
        <Probe />
      </LiveChatSocketProvider>
    ));
    if (!socket) throw new Error("live chat socket context was not provided");
    socket.acquire();
    const connection = FakeSocket.instances[0];
    if (!connection) throw new Error("the provider did not open a connection");
    connection.open();
    flush();
    expect(socket.connectionState()).toBe("open");

    // A write from the provider's own cleanup throws in development builds,
    // and teardown would then report it instead of finishing quietly.
    expect(() => unmount()).not.toThrow();
    expect(connection.close).toHaveBeenCalledOnce();
    expect(connection.onclose).toBeNull();
  });
});
