import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import { ApiContractError } from "../generated";
import { uploadWithProgress } from "../services/upload_with_progress";
import { isSuperuser, session, sessionReset } from "../state/auth";
import { signIn } from "./session_fixture";

/** The one request an upload makes, answered by the test. */
class FakeUpload {
  static last: FakeUpload | undefined;
  status = 0;
  responseText = "";
  withCredentials = false;
  upload: { onprogress: ((event: ProgressEvent) => void) | null } = { onprogress: null };
  onload: (() => void) | null = null;
  onerror: (() => void) | null = null;
  open = vi.fn();
  setRequestHeader = vi.fn();
  send = vi.fn(() => {
    FakeUpload.last = this;
  });

  respond(status: number, body: string): void {
    this.status = status;
    this.responseText = body;
    this.onload?.();
  }
}

const upload = (url: string) =>
  uploadWithProgress<{ id: string }>({ url, formData: new FormData(), onProgress: () => {} });

describe("progress upload responses", () => {
  const assign = vi.fn();

  beforeEach(() => {
    assign.mockReset();
    sessionReset();
    vi.stubGlobal("XMLHttpRequest", FakeUpload);
    vi.stubGlobal("location", {
      pathname: "/projects",
      search: "",
      hash: "",
      origin: "https://cyhdev.example",
      set href(value: string) {
        assign(value);
      },
    });
  });

  afterEach(() => vi.unstubAllGlobals());

  it("resolves the parsed envelope and sends the cookie", async () => {
    signIn("superuser");
    const pending = upload("/api/wasm-modules");
    expect(FakeUpload.last?.withCredentials).toBe(true);
    FakeUpload.last?.respond(200, JSON.stringify({ success: true, data: { id: "a" } }));
    await expect(pending).resolves.toMatchObject({ data: { id: "a" } });
  });

  it("keeps the session when an upload is refused", async () => {
    signIn("superuser");
    const pending = upload("/api/wasm-modules");
    FakeUpload.last?.respond(403, JSON.stringify({ message: "Not allowed" }));
    await expect(pending).rejects.toBeInstanceOf(ApiContractError);
    expect(session().kind).toBe("signed-in");
    expect(isSuperuser()).toBe(true);
    expect(assign).not.toHaveBeenCalled();
  });

  it("drops the superuser controls when an administrative upload is refused", async () => {
    signIn("superuser");
    const pending = upload("/api/admin/imports");
    FakeUpload.last?.respond(403, "");
    await expect(pending).rejects.toBeInstanceOf(ApiContractError);
    expect(session().kind).toBe("signed-in");
    expect(isSuperuser()).toBe(false);
  });

  it("ends the session when the upload has no session", async () => {
    signIn();
    const pending = upload("/api/wasm-modules");
    FakeUpload.last?.respond(401, "");
    await expect(pending).rejects.toBeInstanceOf(ApiContractError);
    expect(session().kind).toBe("anonymous");
    expect(assign).toHaveBeenCalledWith("/login?next=%2Fprojects");
  });
});
