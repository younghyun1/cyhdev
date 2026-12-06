import {
  Errored,
  Loading,
  type ParentComponent,
  onSettled,
  createEffect,
} from "solid-js";
import TopBar from "./components/TopBar";
import BottomBar from "./components/BottomBar";
import CommandPaletteHost from "./components/CommandPaletteHost";
import { theme, applyTheme } from "./state/theme";
import { hydrateSession } from "./services/session";
import { sessionAnonymous } from "./state/auth";
import { applyLocale, loadUiTextBundle, locale, t } from "./state/i18n";
import { LiveChatSocketProvider } from "./state/live_chat_socket";
import { RtcProvider } from "./state/rtc";
import { useSiteBarMeasurements } from "./utils/siteBars";
import { useArchiveAccess } from "./components/kcna_archive/access";

const App: ParentComponent = (props) => {
  useSiteBarMeasurements();
  useArchiveAccess();
  onSettled(() => {
    applyLocale(locale());
    void loadUiTextBundle(locale());
    // An unanswered first question reads as signed out; guarded pages then
    // send the visitor to the login form instead of waiting forever.
    hydrateSession().catch(() => sessionAnonymous());
  });
  createEffect(
    () => theme(),
    (mode) => applyTheme(mode),
  );

  return (
    <LiveChatSocketProvider>
      <RtcProvider>
        <div
          id="app-root"
          class="transition-colors duration-90 min-h-screen flex flex-col bg-transparent text-ink overflow-x-clip"
        >
          <TopBar />

          <main class="site-main flex-1 min-h-0 pt-12 sm:pt-14">
            <Errored
              fallback={(err, reset) => {
                const message = () => {
                  const e = err();
                  return e instanceof Error ? e.message : t("app.error.unknown");
                };
                return (
                  <div class="flex flex-col items-center justify-center min-h-[40vh] px-4 text-center">
                    <h2 class="text-2xl font-bold text-danger mb-2">
                      {t("app.error.title")}
                    </h2>
                    <p class="text-sm text-ink-muted mb-4 max-w-md">
                      {message()}
                    </p>
                    <button
                      class="px-4 py-2 text-sm font-medium rounded-sm border border-line hover:bg-surface-2 transition-colors"
                      onClick={reset}
                    >
                      {t("app.error.try_again")}
                    </button>
                  </div>
                );
              }}
            >
              <Loading>{props.children}</Loading>
            </Errored>
          </main>

          <BottomBar />
        </div>
        <CommandPaletteHost />
      </RtcProvider>
    </LiveChatSocketProvider>
  );
};

export default App;
