import { Show, createEffect, createSignal } from "solid-js";
import { useLocation } from "@solidjs/router";
import { latestAuthenticated, latestUser, sessionAnonymous } from "../state/auth";
import { authApi } from "../services/all_api";
import { pageStyles } from "../styles/pageStyles";
import LanguageSelect from "./LanguageSelect";
import ThemeToggle from "./ThemeToggle";
import AppearanceMenu from "./AppearanceMenu";
import CommandPaletteButton from "./CommandPaletteButton";
import type { UiTextKey } from "../i18n/keys";
import { t } from "../state/i18n";
import AdminNavigation from "./AdminNavigation";
import MobileDrawer from "./MobileDrawer";
import ProfileMenu from "./ProfileMenu";
import PublicNavigation, { NAV_LINKS } from "./PublicNavigation";
import { createDismissable } from "../utils/dismissable";
import { createMediaQuery } from "../utils/mediaQuery";

/** Phone titles for routes outside the navigation; anything else shows the site title. */
const ROUTE_TITLES: Readonly<Record<string, UiTextKey>> = {
  login: "page.login.title",
  register: "page.signup.title",
  "find-password": "page.find_password.title",
  "reset-password": "page.reset_password.title",
  "verify-email": "page.verify_email.title",
  "edit-profile": "page.edit_profile.title",
  admin: "top_bar.admin.title",
  "404": "page.not_found.title",
  "under-construction": "not_found.title",
};

const TopBar = () => {
  const location = useLocation();
  const isMobile = createMediaQuery("(max-width: 767px)");
  const [menuOpen, setMenuOpen] = createSignal(false);
  const [sidebarOpen, setSidebarOpen] = createSignal(false);
  let menuRoot: HTMLDivElement | undefined;
  let menuTrigger: HTMLButtonElement | undefined;

  // The profile menu closes the same way as the other header popovers: an
  // outside press, Escape with focus back on the avatar, or focus moving on.
  const menuDismissable = createDismissable({
    root: () => menuRoot,
    trigger: () => menuTrigger,
    onDismiss: () => setMenuOpen(false),
  });
  const closeMenu = () => {
    setMenuOpen(false);
    menuDismissable.disarm();
  };
  const toggleMenu = () => {
    if (menuDismissable.armed()) {
      closeMenu();
      return;
    }
    setMenuOpen(true);
    menuDismissable.arm();
  };

  const handleLogout = async () => {
    try {
      await authApi.logout();
    } catch {
      // Local authority must still be cleared if the session is already gone.
    }
    sessionAnonymous();
    closeMenu();
    setSidebarOpen(false);
  };

  createEffect(
    () => location.pathname,
    () => {
      setSidebarOpen(false);
      closeMenu();
    },
  );

  createEffect(
    () => isMobile(),
    (mobile) => {
      if (!mobile) setSidebarOpen(false);
    },
  );

  const isActive = (href: string) => {
    const pathname = location.pathname || "/";
    if (href === "/") return pathname === "/";
    return pathname === href || pathname.startsWith(`${href}/`);
  };

  const titleFromPath = () => {
    const pathname = location.pathname || "/";
    if (pathname === "/") return t("top_bar.nav.home");
    const segment = pathname.replace(/^\/+/, "").split("/")[0] || "";
    const match = NAV_LINKS.find((link) => link.href === `/${segment}`);
    if (match) return t(match.labelKey);
    return t(ROUTE_TITLES[segment] ?? "top_bar.site_title");
  };

  return (
    <>
      <header
        data-site-bar="top"
        class="site-header site-header-glass fixed inset-x-0 top-0 z-40 text-ink transition-colors duration-90"
      >
        <div class="w-full px-3 sm:px-4 lg:px-6">
          <div class="site-header-row flex items-center justify-between gap-2 py-2 sm:py-3">
            <div class="site-header-leading flex min-w-0 flex-1 items-center gap-3 sm:gap-6">
              <button
                id="mobile-navigation-trigger"
                type="button"
                class="site-header-menu-button md:hidden p-1 text-ink-muted hover:text-ink hover:bg-surface-2 rounded-sm"
                onClick={() => setSidebarOpen(true)}
                aria-label={t("top_bar.aria.open_sidebar")}
                aria-haspopup="dialog"
                aria-expanded={sidebarOpen() ? "true" : "false"}
              >
                <svg
                  class="w-6 h-6"
                  fill="none"
                  stroke="currentColor"
                  stroke-width="2"
                  viewBox="0 0 24 24"
                  aria-hidden="true"
                >
                  <path
                    stroke-linecap="round"
                    stroke-linejoin="round"
                    d="M4 6h16M4 12h16M4 18h16"
                  />
                </svg>
              </button>

              <a
                href="/"
                class="site-header-brand min-w-0 shrink-0 font-mono text-lg sm:text-xl md:text-2xl font-bold tracking-tight whitespace-nowrap"
              >
                <span class="site-header-mobile-title block md:hidden" title={titleFromPath()}>
                  {titleFromPath()}
                </span>
                <span class="hidden md:block">{t("top_bar.site_title")}</span>
              </a>

              <nav class="site-header-navigation hidden md:block flex-1 md:overflow-visible">
                <ul class="flex items-center">
                  <PublicNavigation variant="desktop" isActive={isActive} />
                  <AdminNavigation variant="desktop" isActive={isActive} />
                </ul>
              </nav>
            </div>

            {/* Phones keep every other control in the drawer. */}
            <div class="site-header-mobile-actions flex shrink-0 items-center md:hidden">
              <Show
                when={latestAuthenticated()}
                fallback={
                  <a href="/login" class="site-header-mobile-login">
                    <span class="site-nav-label">{t("top_bar.auth.login")}</span>
                  </a>
                }
              >
                <a
                  href="/edit-profile"
                  class="site-header-mobile-avatar"
                  aria-label={t("top_bar.profile.edit")}
                >
                  <img
                    src={
                      latestUser()?.user_profile_picture?.user_profile_picture_link ||
                      "/default-profile.png"
                    }
                    alt=""
                    width="32"
                    height="32"
                  />
                </a>
              </Show>
            </div>

            <div class="site-header-actions flex shrink-0 items-center gap-2">
              <CommandPaletteButton />
              <ThemeToggle />
              <AppearanceMenu />
              <LanguageSelect />
              <Show
                when={latestAuthenticated()}
                fallback={
                  <a
                    href="/login"
                    class={`${pageStyles.buttonSecondary} site-header-login`}
                  >
                    <span class="site-nav-label">{t("top_bar.auth.login")}</span>
                  </a>
                }
              >
                <div class="flex items-center gap-2 sm:gap-3">
                  {/* The block follows the interface direction so it sits against the avatar; each line takes its own direction. */}
                  <div class="site-header-identity hidden sm:flex flex-col items-end select-none">
                    <span class="font-medium text-xs sm:text-sm" dir="auto">
                      {latestUser()?.user_info?.user_name}
                    </span>
                    <span class="text-[10px] sm:text-xs text-ink-faint" dir="ltr">
                      {latestUser()?.user_info?.user_email}
                    </span>
                  </div>
                  <div class="relative" ref={(element) => (menuRoot = element)}>
                    <button
                      ref={(element) => (menuTrigger = element)}
                      type="button"
                      class="menu-toggle profile-picture"
                      aria-label={t("top_bar.aria.open_user_menu")}
                      aria-haspopup="menu"
                      aria-expanded={menuOpen() ? "true" : "false"}
                      onClick={toggleMenu}
                    >
                      <img
                        src={
                          latestUser()?.user_profile_picture
                            ?.user_profile_picture_link || "/default-profile.png"
                        }
                        alt={t("profile.picture_alt")}
                        width="40"
                        height="40"
                        class="w-8 h-8 sm:w-10 sm:h-10 rounded-full border-2 border-line object-cover transition ring-2 ring-transparent hover:ring-accent"
                      />
                    </button>
                    <Show when={menuOpen()}>
                      <ProfileMenu
                        onSelect={closeMenu}
                        onLogout={() => void handleLogout()}
                      />
                    </Show>
                  </div>
                </div>
              </Show>
            </div>
          </div>
        </div>
      </header>

      <Show when={sidebarOpen()}>
        <MobileDrawer
          onClose={() => setSidebarOpen(false)}
          onLogout={() => void handleLogout()}
        >
          <PublicNavigation
            variant="mobile"
            isActive={isActive}
            onNavigate={() => setSidebarOpen(false)}
          />
          <AdminNavigation
            variant="mobile"
            isActive={isActive}
            onNavigate={() => setSidebarOpen(false)}
          />
        </MobileDrawer>
      </Show>
    </>
  );
};

export default TopBar;
