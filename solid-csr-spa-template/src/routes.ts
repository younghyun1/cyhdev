import { lazy } from "solid-js";
import { defineRoutes } from "@solidjs/router";

import Home from "./pages/home";
import { withAuth } from "./components/RequireAuth";
import { withSuperuser } from "./components/RequireSuperuser";
import { withArchiveAccess } from "./components/kcna_archive/RequireArchiveAccess";
// Constants and types only, so the About pages and their copy stay lazy.
import {
  ABOUT_BLOG_PAGE_IDS,
  ABOUT_ME_PAGE_IDS,
} from "./pages/about-locales/content_types";

export const routes = defineRoutes([
  {
    path: "/",
    component: Home,
  },
  {
    path: "/about",
    children: [
      { path: "/", component: lazy(() => import("./pages/about")) },
      {
        path: "/:page",
        // Every page id after the overview, which is the section root. The
        // filter follows the content, so a new page cannot lack a route.
        matchFilters: { page: ABOUT_ME_PAGE_IDS.slice(1) },
        component: lazy(() => import("./pages/about")),
      },
    ],
  },
  {
    path: "/about-blog",
    children: [
      { path: "/", component: lazy(() => import("./pages/about_blog")) },
      {
        path: "/:page",
        matchFilters: { page: ABOUT_BLOG_PAGE_IDS.slice(1) },
        component: lazy(() => import("./pages/about_blog")),
      },
    ],
  },
  {
    path: "/find-password",
    component: lazy(() => import("./pages/find_password")),
  },
  {
    path: "/reset-password",
    component: lazy(() => import("./pages/reset_password")),
  },
  {
    path: "/verify-email",
    component: lazy(() => import("./pages/verify_email")),
  },
  {
    path: "/blog",
    children: [
      {
        path: "/",
        component: lazy(() => import("./pages/posts/List")),
      },
      {
        path: "/new",
        component: withAuth(lazy(() => import("./pages/posts/New"))),
      },
      {
        path: "/:post_id/edit",
        component: withAuth(lazy(() => import("./pages/posts/Edit"))),
      },
      {
        path: "/:post_id",
        component: lazy(() => import("./pages/posts/View")),
      },
    ],
  },
  {
    path: "/forum",
    children: [
      {
        path: "/",
        component: lazy(() => import("./pages/forum/List")),
      },
      {
        path: "/new",
        component: withAuth(lazy(() => import("./pages/forum/New"))),
      },
      {
        path: "/notifications",
        component: withAuth(
          lazy(() => import("./pages/forum/Notifications")),
        ),
      },
      {
        path: "/:topic_id",
        component: lazy(() => import("./pages/forum/Topic")),
      },
    ],
  },
  {
    path: "/visitor-board",
    component: lazy(() => import("./pages/visitor_board")),
  },
  {
    path: "/live-chat",
    component: lazy(() => import("./pages/live_chat")),
  },
  {
    path: "/users/:userName",
    component: lazy(() => import("./pages/user_info")),
  },
  {
    path: "/photographs",
    component: lazy(() => import("./pages/photographs")),
    // The detail view is a URL-synced modal: the param route keeps the gallery
    // page mounted (no remount) while /photographs/:photograph_id is active, so
    // infinite-scroll state and the open modal persist. The page reads the id
    // from the location; the child renders nothing.
    children: [
      { path: "/", component: () => null },
      { path: "/:photograph_id", component: () => null },
    ],
  },
  {
    path: "/projects",
    component: lazy(() => import("./pages/projects")),
  },
  {
    path: "/minecraft",
    component: lazy(() => import("./pages/minecraft")),
  },
  // The KCNA archive is open to whoever its audience admits; its status page
  // is for superusers. Each page renders the shared section layout itself, so
  // every route carries the guard, which shows Not Found instead of sign-in.
  {
    path: "/projects/kcna-archive",
    component: withArchiveAccess(
      lazy(() => import("./pages/kcna_archive/Search")),
    ),
  },
  {
    path: "/projects/kcna-archive/documents/:documentId",
    component: withArchiveAccess(
      lazy(() => import("./pages/kcna_archive/Document")),
    ),
  },
  {
    path: "/projects/kcna-archive/trends",
    component: withArchiveAccess(
      lazy(() => import("./pages/kcna_archive/Trends")),
    ),
  },
  {
    path: "/projects/kcna-archive/status",
    component: withArchiveAccess(
      lazy(() => import("./pages/kcna_archive/Status")),
      "manage",
    ),
  },
  {
    path: "/geo-ip-db",
    component: lazy(() => import("./pages/geo_ip_info")),
  },
  {
    path: "/eu5-locations-db",
    component: lazy(() => import("./pages/eu5_locations_db")),
  },
  {
    path: "/backend-stats",
    component: lazy(() => import("./pages/backend_stats")),
  },
  {
    path: "/login",
    component: lazy(() => import("./pages/login")),
  },
  {
    path: "/register",
    component: lazy(() => import("./pages/signup")),
  },
  {
    path: "/edit-profile",
    component: withAuth(lazy(() => import("./pages/edit_profile"))),
  },
  {
    path: "/admin/minecraft",
    component: withAuth(
      withSuperuser(lazy(() => import("./pages/admin_minecraft"))),
    ),
  },
  {
    path: "/admin/kcna-archive",
    component: withAuth(
      withSuperuser(lazy(() => import("./pages/admin_kcna_archive"))),
    ),
  },
  {
    path: "/admin/authorization",
    component: withAuth(
      withSuperuser(lazy(() => import("./pages/admin_authorization"))),
    ),
  },
  {
    path: "/admin/operations",
    component: withAuth(
      withSuperuser(lazy(() => import("./pages/admin_operations"))),
    ),
  },
  {
    path: "/under-construction",
    component: lazy(() => import("./errors/404")),
  },
  {
    path: "/404",
    component: lazy(() => import("./errors/404")),
  },
  {
    path: "*404",
    component: lazy(() => import("./errors/404")),
  },
]);
