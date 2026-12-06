import { createSignal, For, onSettled, Show } from "solid-js";

import AdminWorkspace from "../components/admin/AdminWorkspace";
import type { AuthorizationUserItem } from "../components/admin/authorizationTypes";
import { authorizationAdminApi } from "../services/contracts/authorization";
import {
  kcnaArchiveApi,
  type ArchiveReaderItem,
  type ArchiveReadersResponse,
} from "../services/contracts/kcna_archive";
import { locale, t } from "../state/i18n";
import { archiveAccess, setArchiveAccess } from "../state/kcna_archive_access";
import { pageStyles } from "../styles/pageStyles";
import { formatTimestamp } from "../utils/kcna_archive/format";
import { ARCHIVE_PATH } from "../utils/kcna_archive/routes";
import "../styles/kcna-archive-admin.css";

/** Matches shown for one search; the search is refined rather than paged. */
const MATCH_LIMIT = 20;

type Readers = ReadonlyArray<ArchiveReaderItem>;

/** The reader list as the page knows it. `last` is the list from before a failed read, if there was one. */
type ReaderList =
  | { readonly state: "loading" }
  | { readonly state: "failed"; readonly last: Readers | null }
  | { readonly state: "ready"; readonly readers: Readers };

/** One search of the member directory. Only `found` has matches, so none outlive their search. */
type Lookup =
  | { readonly state: "idle" }
  | { readonly state: "searching" }
  | { readonly state: "failed" }
  | { readonly state: "found"; readonly matches: ReadonlyArray<AuthorizationUserItem> };

/** One change to the list; a single change runs at a time. */
type Change =
  | { readonly state: "idle" }
  | { readonly state: "pending"; readonly userId: string }
  | { readonly state: "saved" }
  | { readonly state: "failed" };

/** The accounts allowed to read the KCNA archive. Superusers always may and are not listed. */
export default function AdminKcnaArchive() {
  const [readerList, setReaderList] = createSignal<ReaderList>({ state: "loading" });
  const [search, setSearch] = createSignal("");
  const [lookup, setLookup] = createSignal<Lookup>({ state: "idle" });
  const [change, setChange] = createSignal<Change>({ state: "idle" });

  /** The list to show and to check accounts against, or `null` while none has been read. */
  const readers = (): Readers | null => {
    const list = readerList();
    switch (list.state) {
      case "ready":
        return list.readers;
      case "failed":
        return list.last;
      case "loading":
        return null;
    }
  };

  const apply = (response: ArchiveReadersResponse): void => {
    setReaderList({ state: "ready", readers: response.readers });
    // The "administrators only" badge follows the list at once.
    const current = archiveAccess();
    if (current !== null) setArchiveAccess({ ...current, adminOnly: response.readers.length === 0 });
  };

  const load = async (): Promise<void> => {
    const last = readers();
    setReaderList({ state: "loading" });
    try {
      apply(await kcnaArchiveApi.readers());
    } catch (error) {
      console.error(error);
      setReaderList({ state: "failed", last });
    }
  };

  onSettled(() => {
    void load();
  });

  const listed = (userId: string): boolean =>
    readers()?.some((reader) => reader.userId === userId) === true;

  const find = async (event: SubmitEvent): Promise<void> => {
    event.preventDefault();
    const term = search().trim();
    if (term === "") {
      setLookup({ state: "idle" });
      return;
    }
    setLookup({ state: "searching" });
    try {
      const response = await authorizationAdminApi.users({ search: term, limit: MATCH_LIMIT });
      setLookup({ state: "found", matches: response.data.users });
    } catch (error) {
      console.error(error);
      setLookup({ state: "failed" });
    }
  };

  const pending = (): boolean => change().state === "pending";
  /** Whether the change in flight is for this account. */
  const pendingFor = (userId: string): boolean => {
    const current = change();
    return current.state === "pending" && current.userId === userId;
  };

  const update = async (userId: string, action: "grant" | "revoke"): Promise<void> => {
    if (pending()) return;
    setChange({ state: "pending", userId });
    try {
      apply(
        action === "grant"
          ? await kcnaArchiveApi.grantReader(userId)
          : await kcnaArchiveApi.revokeReader(userId),
      );
      setChange({ state: "saved" });
    } catch (error) {
      console.error(error);
      setChange({ state: "failed" });
    }
  };

  const matches = (): ReadonlyArray<AuthorizationUserItem> | undefined => {
    const current = lookup();
    return current.state === "found" ? current.matches : undefined;
  };

  return (
    <AdminWorkspace>
      <div class="kcna-access">
        <header class="kcna-access-head">
          <h1 class={pageStyles.titleSm}>{t("kcna.access.title")}</h1>
          <a class={pageStyles.link} href={ARCHIVE_PATH}>
            {t("kcna.title")}
          </a>
        </header>
        <p class="kcna-access-description">{t("kcna.access.description")}</p>

        <Show when={change().state === "saved"}>
          <p class={pageStyles.alertSuccess} role="status">
            {t("kcna.access.saved")}
          </p>
        </Show>
        <Show when={change().state === "failed"}>
          <p class={pageStyles.alertError} role="alert">
            {t("kcna.access.failed")}
          </p>
        </Show>

        <section class="kcna-access-section" aria-labelledby="kcna-access-readers">
          <h2 id="kcna-access-readers" class="kcna-access-heading">
            {t("kcna.access.readers")}
          </h2>
          <Show when={readerList().state === "loading"}>
            <ul class="kcna-access-list" data-list="readers" aria-busy="true">
              <li class="kcna-access-empty" role="status">
                {t("common.loading")}
              </li>
            </ul>
          </Show>
          <Show when={readerList().state === "failed"}>
            <div class={pageStyles.alertError} role="alert">
              <span>{t("kcna.failure.unavailable")}</span>{" "}
              <button type="button" class={pageStyles.link} onClick={() => void load()}>
                {t("kcna.state.retry")}
              </button>
            </div>
          </Show>
          <Show when={readers()}>
            {(current) => (
              <ul class="kcna-access-list" data-list="readers">
                <For
                  each={current()}
                  fallback={<li class="kcna-access-empty">{t("kcna.access.empty")}</li>}
                >
                  {(reader) => (
                    <li class="kcna-access-row">
                      <span class="kcna-access-who">
                        <span class="kcna-access-name" dir="auto">
                          {reader.userName}
                        </span>
                        <span class="kcna-access-detail" dir="ltr">
                          {reader.userEmail}
                        </span>
                        <span class="kcna-access-detail">
                          {formatTimestamp(reader.grantedAt, locale())}
                        </span>
                      </span>
                      <button
                        type="button"
                        class="kcna-access-action"
                        disabled={pending()}
                        aria-busy={pendingFor(reader.userId) ? "true" : "false"}
                        onClick={() => void update(reader.userId, "revoke")}
                      >
                        {t("kcna.access.remove")}
                      </button>
                    </li>
                  )}
                </For>
              </ul>
            )}
          </Show>
        </section>

        <section class="kcna-access-section">
          <form class="kcna-access-search" onSubmit={(event) => void find(event)}>
            <label class="kcna-access-heading" for="kcna-access-search">
              {t("kcna.access.find")}
            </label>
            <div class="kcna-access-search-row">
              <input
                id="kcna-access-search"
                class={pageStyles.input}
                type="search"
                dir="auto"
                maxlength={100}
                value={search()}
                onInput={(event) => setSearch(event.currentTarget.value)}
              />
              <button type="submit" class="kcna-access-action" disabled={lookup().state === "searching"}>
                {lookup().state === "searching" ? t("common.searching") : t("kcna.search.submit")}
              </button>
            </div>
          </form>
          <Show when={lookup().state === "failed"}>
            <p class={pageStyles.alertError} role="alert">
              {t("kcna.failure.unavailable")}
            </p>
          </Show>
          <Show when={matches()}>
            {(found) => (
              <ul class="kcna-access-list" data-list="matches">
                <For
                  each={found()}
                  fallback={<li class="kcna-access-empty">{t("kcna.access.no_match")}</li>}
                >
                  {(user) => (
                    <li class="kcna-access-row">
                      <span class="kcna-access-who">
                        <span class="kcna-access-name" dir="auto">
                          {user.user_name}
                        </span>
                        <span class="kcna-access-detail" dir="ltr">
                          {user.user_email}
                        </span>
                      </span>
                      <button
                        type="button"
                        class="kcna-access-action"
                        disabled={pending() || readers() === null || listed(user.user_id)}
                        aria-busy={pendingFor(user.user_id) ? "true" : "false"}
                        onClick={() => void update(user.user_id, "grant")}
                      >
                        {t("kcna.access.allow")}
                      </button>
                    </li>
                  )}
                </For>
              </ul>
            )}
          </Show>
        </section>
      </div>
    </AdminWorkspace>
  );
}
