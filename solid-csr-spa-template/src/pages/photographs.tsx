import {
  createSignal,
  createEffect,
  flush,
  For,
  Repeat,
  Show,
  onSettled,
  createMemo,
  untrack,
  lazy,
  Loading,
} from "solid-js";
import { useNavigate, useLocation } from "@solidjs/router";
import type { RouteSectionProps } from "@solidjs/router";
import { photographyApi } from "../services/all_api";
import { isSuperuser } from "../state/auth";
import { pageStyles } from "../styles/pageStyles";
import "../styles/photographs.css";

import type {
  GetPhotographsResponse,
  PhotographItem,
  ReadPhotographResponse,
} from "../generated";
import { t, tx, locale } from "../state/i18n";
import PhotographSocial from "../components/photographs/PhotographSocial";
import PhotoStageImage from "../components/photographs/PhotoStageImage";
import {
  trackFromUpload,
  setBatchCompletionHandler,
  activeBatchCount,
} from "../state/photo_batches";
import { createMediaQuery } from "../utils/mediaQuery";
import { formatCaptureTime, photographMonth } from "../utils/captureTime";
import { MobileDialog } from "../components/MobileDialog";

const loadBatchUploadFields = () =>
  import("../components/photographs/BatchUploadFields");
const loadProcessingModal = () =>
  import("../components/photographs/ProcessingModal");
const loadPhotographMap = () =>
  import("../components/photographs/PhotographMap");
const BatchUploadFields = lazy(loadBatchUploadFields);
const ProcessingModal = lazy(loadProcessingModal);
const PhotographMap = lazy(loadPhotographMap);

export default function Photographs(props: RouteSectionProps) {
  const isMobile = createMediaQuery("(max-width: 767px)");
  // Numbered pages require one page size for the lifetime of the loaded list.
  // Resizing changes the layout without shifting the server's next offset.
  const pageSize = untrack(isMobile) ? 12 : 24;
  // State
  const [photos, setPhotos] = createSignal<PhotographItem[]>([]);
  const [page, setPage] = createSignal(1);
  const [loading, setLoading] = createSignal(false);
  const [hasMore, setHasMore] = createSignal(true);
  const [error, setError] = createSignal<string | null>(null);

  // Layout State for Masonry LTR
  const [numColumns, setNumColumns] = createSignal(1);

  // Modals
  const [showUpload, setShowUpload] = createSignal(false);

  // Selection Mode State
  const [isSelectionMode, setIsSelectionMode] = createSignal(false);
  const [selectedForDeletion, setSelectedForDeletion] = createSignal<
    Set<string>
  >(new Set());

  // Upload Form State (batch)
  const [uploading, setUploading] = createSignal(false);
  const [uploadProgress, setUploadProgress] = createSignal(0);
  const [showProcessing, setShowProcessing] = createSignal(false);
  let detailTouchStartX = 0;
  let detailTouchStartY = 0;

  // Desktop warms the detail map for every visitor, but the upload form (with
  // leaflet-geosearch) and the processing modal only once the viewer is known
  // to be a superuser, since nobody else can open them. A failed preload is
  // ignored; rendering the lazy component requests its chunk on its own.
  onSettled(() => {
    if (isMobile()) return;
    loadPhotographMap().catch(() => {});
  });
  createEffect(
    () => !isMobile() && isSuperuser() === true,
    (preloadAdminTools) => {
      if (!preloadAdminTools) return;
      Promise.all([loadBatchUploadFields(), loadProcessingModal()]).catch(
        () => {},
      );
    },
  );

  // --- URL-synced detail modal ---
  // The detail view is /photographs/:photograph_id rendered as a modal over the
  // (persistent) gallery. The id is read from the location so the gallery is not
  // remounted; opening/closing/navigating is just navigation.
  const navigate = useNavigate();
  const location = useLocation();
  const detailId = createMemo(() => {
    const m = location.pathname.match(/^\/photographs\/([^/]+)\/?$/);
    return m?.[1] ?? null;
  });
  const openPhoto = (id: string) => navigate(`/photographs/${id}`);
  const closePhoto = () => navigate("/photographs");

  // Resolve the route id to a photo once per route change: the already-loaded
  // list's entry when it has one (so prev/next is instant), else nothing until
  // the detail read below answers. The list is deliberately read without
  // tracking, so an infinite-scroll append or a reload of the grid neither
  // swaps the open photograph nor refetches it.
  const routed = createMemo(() => {
    const id = detailId();
    if (!id) return null;
    const listed = untrack(photos).find((p) => p.photograph_id === id);
    return { id, listed: listed ?? null };
  });

  // The detail a cold deep link fetched to find its photograph. Reading a
  // detail counts a view, so the social block is handed this response instead
  // of asking again. It resets with every route change: a later visit to the
  // same photograph is a new view with fresh votes and comments.
  const [coldDetail, setColdDetail] = createSignal<ReadPhotographResponse | null>(
    () => {
      routed();
      return null;
    },
  );

  // Derived rather than written by the route effect, so the viewer opens and
  // closes in the same render as the address that names it.
  const selectedPhoto = createMemo<PhotographItem | null>(() => {
    const route = routed();
    if (!route) return null;
    return route.listed ?? coldDetail()?.photograph ?? null;
  });

  createEffect(routed, (route) => {
    if (!route || route.listed) return;
    let cancelled = false;
    photographyApi
      .getPhotographDetail(route.id)
      .then((resp) => {
        if (!cancelled) setColdDetail(resp.data);
      })
      .catch((err: unknown) => {
        console.error("Failed to load photograph detail:", err);
        if (!cancelled) navigate("/photographs", { replace: true });
      });
    return () => {
      cancelled = true;
    };
  });

  // --- Layout Logic: month-year segments, each a masonry block ---
  interface PhotoSegment {
    key: string;
    label: string;
    photos: PhotographItem[];
  }

  const segments = createMemo<PhotoSegment[]>(() => {
    const groups = new Map<string, PhotoSegment>();
    const language = locale();
    for (const p of photos()) {
      // Filed by the month on the camera, the same for every viewer.
      const month = photographMonth(p, language);
      let g = groups.get(month.key);
      if (!g) {
        g = { ...month, photos: [] };
        groups.set(month.key, g);
      }
      g.photos.push(p);
    }
    // Newest month first. Photos within a segment keep fetch order (shot_at desc).
    return Array.from(groups.values()).sort((a, b) =>
      a.key < b.key ? 1 : a.key > b.key ? -1 : 0,
    );
  });

  // Distribute a segment's photos LTR across the responsive column count.
  const columnsFor = (list: PhotographItem[]) => {
    const n = numColumns();
    const cols = Array.from({ length: n }, () => [] as PhotographItem[]);
    list.forEach((photo, i) => {
      cols[i % n]!.push(photo);
    });
    return cols;
  };

  const netVotes = (p: PhotographItem) =>
    p.photograph_total_upvotes - p.photograph_total_downvotes;

  const handleDelete = async () => {
    const ids = Array.from(selectedForDeletion());
    if (ids.length === 0) return;
    if (
      !confirm(
        tx("photos.delete_confirm", { count: ids.length }),
      )
    )
      return;

    try {
      setLoading(true);
      await photographyApi.deletePhotographs(ids);
      setPhotos((prev) =>
        prev.filter((p) => !selectedForDeletion().has(p.photograph_id)),
      );
      setIsSelectionMode(false);
      setSelectedForDeletion(new Set<string>());
    } catch (e) {
      alert(tx("photos.delete_failed", { error: String(e) }));
    } finally {
      setLoading(false);
    }
  };

  const toggleSelection = (id: string) => {
    setSelectedForDeletion((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  };

  // Calculate columns based on window width
  onSettled(() => {
    const updateColumns = () => {
      const w = window.innerWidth;
      if (w >= 1280) setNumColumns(4);
      else if (w >= 1024) setNumColumns(3);
      else if (w >= 640) setNumColumns(2);
      else setNumColumns(1);
    };

    updateColumns();
    window.addEventListener("resize", updateColumns);
    return () => window.removeEventListener("resize", updateColumns);
  });

  // The sentinel below the grid asks for the next page when it scrolls into
  // view. An IntersectionObserver reports only crossings, so a page too short
  // to push the sentinel out of view would stall the gallery; observing it
  // again after a page lands makes the observer report where the sentinel is
  // now, and the next page loads while it is still in view. A failed page is
  // not observed again, so a failing server is not asked in a loop; scrolling
  // away and back asks again.
  let sentinelEl: HTMLElement | null = null;
  let sentinelObserver: IntersectionObserver | null = null;
  const observeSentinelAgain = () => {
    if (!sentinelObserver || !sentinelEl) return;
    sentinelObserver.unobserve(sentinelEl);
    sentinelObserver.observe(sentinelEl);
  };

  // Load photos. The plain flag guards re-entrancy: loading() alone is not
  // enough under microtask batching (a second sync call would still read false).
  let fetchInFlight = false;
  const fetchPhotos = async () => {
    if (fetchInFlight || loading() || !hasMore()) return;
    fetchInFlight = true;
    setLoading(true);
    let morePages = false;
    try {
      const resp = await photographyApi.getPhotographs(page(), pageSize);
      const data: GetPhotographsResponse = resp.data;

      if (data.items.length === 0) {
        setHasMore(false);
      } else {
        setPhotos((prev) => [...prev, ...data.items]);
        setPage((p) => p + 1);
        setHasMore(data.pagination.has_next);
        morePages = data.pagination.has_next;
      }
    } catch (err: unknown) {
      console.error("Failed to fetch photos:", err);
      setError(t("photos.load_failed"));
    } finally {
      fetchInFlight = false;
      setLoading(false);
    }
    if (morePages) observeSentinelAgain();
  };

  // Initial load
  onSettled(() => {
    void fetchPhotos();
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries[0]?.isIntersecting && hasMore() && !loading()) {
          void fetchPhotos();
        }
      },
      { threshold: 0.5 },
    );
    sentinelObserver = observer;

    sentinelEl = document.getElementById("scroll-sentinel");
    if (sentinelEl) observer.observe(sentinelEl);

    return () => {
      observer.disconnect();
      sentinelObserver = null;
    };
  });

  // Handle batch upload: fire the request, start tracking, open Processing.
  const handleBatchUpload = async (formData: FormData) => {
    setUploading(true);
    setUploadProgress(0);
    try {
      const resp = await photographyApi.batchUpload(formData, {
        onUploadProgress: (percent) => {
          setUploadProgress((prev) => (percent > prev ? percent : prev));
        },
      });
      setUploadProgress(100);
      trackFromUpload(resp.data);
      setShowUpload(false);
      setShowProcessing(true);
    } catch (err: unknown) {
      console.error("Batch upload failed:", err);
      alert(t("photos.upload_failed"));
    } finally {
      setUploading(false);
      setUploadProgress(0);
    }
  };

  // When any tracked batch finishes processing, reload the grid from page 1.
  onSettled(() => {
    setBatchCompletionHandler(() =>
      untrack(() => {
        setPhotos([]);
        setPage(1);
        setHasMore(true);
        // Force queued resets through before fetchPhotos checks its guards.
        flush();
        void fetchPhotos();
      }),
    );
    return () => setBatchCompletionHandler(null);
  });

  // State for external map links popup
  const [showMapLinks, setShowMapLinks] = createSignal(false);

  // External map link generators
  const getGoogleMapsUrl = (lat: number, lon: number) =>
    `https://www.google.com/maps?q=${lat},${lon}`;
  const getGoogleEarthUrl = (lat: number, lon: number) =>
    `https://earth.google.com/web/@${lat},${lon},0a,1000d,35y,0h,0t,0r`;
  const getOpenStreetMapUrl = (lat: number, lon: number) =>
    `https://www.openstreetmap.org/?mlat=${lat}&mlon=${lon}&zoom=15`;

  // Close map links popup when photo changes
  createEffect(
    () => selectedPhoto(),
    () => {
      setShowMapLinks(false);
    },
  );

  // --- Navigation Logic ---
  // Neighbours are resolved from the loaded list and navigated to by URL (the
  // route effect then swaps the modal content). On a cold deep-link the photo is
  // not in the list (idx === -1), so prev/next are unavailable.
  const selectedIndex = createMemo(() => {
    const current = selectedPhoto();
    if (!current) return -1;
    return photos().findIndex((p) => p.photograph_id === current.photograph_id);
  });
  // Full-size links of the loaded neighbours, preloaded by the viewer stage.
  const neighborLinks = createMemo(() => {
    const idx = selectedIndex();
    if (idx === -1) return [];
    const list = photos();
    return [list[idx - 1], list[idx + 1]]
      .filter((p): p is PhotographItem => p !== undefined)
      .map((p) => p.photograph_link);
  });

  const navigatePhoto = async (direction: "prev" | "next") => {
    const current = selectedPhoto();
    if (!current) return;

    const currentPhotos = photos();
    const idx = currentPhotos.findIndex(
      (p) => p.photograph_id === current.photograph_id,
    );
    if (idx === -1) return;

    if (direction === "prev" && idx > 0) {
      const prev = currentPhotos[idx - 1];
      if (prev) openPhoto(prev.photograph_id);
    } else if (direction === "next") {
      if (idx < currentPhotos.length - 1) {
        const next = currentPhotos[idx + 1];
        if (next) openPhoto(next.photograph_id);
      } else if (hasMore() && !loading()) {
        await fetchPhotos();
        const next = photos()[idx + 1];
        if (next) openPhoto(next.photograph_id);
      }
    }
  };

  createEffect(
    // Only listen when a photo is selected
    () => !!selectedPhoto(),
    (open) => {
      if (!open) return;

      const handleKeyDown = (e: KeyboardEvent) =>
        untrack(() => {
          if (e.defaultPrevented) return;
          if (e.key === "Escape" && selectedPhoto()) closePhoto();
          const target = e.target;
          if (
            target instanceof HTMLElement &&
            (target.isContentEditable || target.closest("input, textarea, select"))
          ) {
            return;
          }
          // Arrow keys are physical, so they swap in right-to-left languages.
          const rtl = document.documentElement.dir === "rtl";
          if (e.key === "ArrowLeft") void navigatePhoto(rtl ? "next" : "prev");
          if (e.key === "ArrowRight") void navigatePhoto(rtl ? "prev" : "next");
        });

      window.addEventListener("keydown", handleKeyDown);
      return () => window.removeEventListener("keydown", handleKeyDown);
    },
  );

  return (
    <>
      <main class={pageStyles.page}>
        <div class="flex flex-col items-center w-full">
          {/* Header / Actions */}
          <div class="photographs-toolbar w-full max-w-400 px-6 py-6 flex flex-wrap gap-4 justify-between items-center">
            <h1 class={pageStyles.titleSm}>{t("page.photographs.title")}</h1>
            <Show when={isSuperuser()}>
              <button
                class={pageStyles.buttonPrimary}
                onClick={() => setShowUpload(true)}
              >
                {t("photos.upload_photo")}
              </button>
            </Show>

            <Show when={isSuperuser()}>
              <button
                class={pageStyles.buttonSecondary}
                onClick={() => setShowProcessing(true)}
              >
                {t("photos.processing")}
                <Show when={activeBatchCount() > 0}>
                  <span class="ms-2 inline-flex items-center justify-center rounded-full bg-accent text-paper text-xs font-bold h-5 min-w-5 px-1">
                    {activeBatchCount()}
                  </span>
                </Show>
              </button>
            </Show>

            <div class="photographs-selection-actions flex gap-2 ms-4">
              <Show when={isSuperuser()}>
                <Show
                  when={isSelectionMode()}
                  fallback={
                    <button
                      class={pageStyles.buttonSecondary}
                      onClick={() => setIsSelectionMode(true)}
                    >
                      {t("photos.select")}
                    </button>
                  }
                >
                  <button
                    class={pageStyles.buttonDanger}
                    disabled={selectedForDeletion().size === 0 || loading()}
                    onClick={handleDelete}
                  >
                    {t("common.delete")} ({selectedForDeletion().size})
                  </button>
                  <button
                    class={pageStyles.buttonSecondary}
                    onClick={() => {
                      setIsSelectionMode(false);
                      setSelectedForDeletion(new Set<string>());
                    }}
                  >
                    {t("common.cancel")}
                  </button>
                </Show>
              </Show>
            </div>
          </div>

          {/* Error Message */}
          <Show when={error()}>
            <div class={`${pageStyles.alertError} w-full max-w-400 mb-4`}>
              {error()}
            </div>
          </Show>

          {/* First-page placeholder. The sentinel below shows text only for
              later pages, so nothing painted near the top moves when the first
              cards replace this block. */}
          <Show when={photos().length === 0 && loading()}>
            <div class="photo-skeleton" role="status">
              <span class="sr-only">{t("common.loading")}</span>
              <div class="photo-skeleton-title" aria-hidden="true" />
              <div class="masonry-grid mx-auto" aria-hidden="true">
                <Repeat count={numColumns()}>
                  {() => (
                    <div class="masonry-column">
                      <div class="photo-card photo-skeleton-card" />
                      <div class="photo-card photo-skeleton-card" />
                    </div>
                  )}
                </Repeat>
              </div>
            </div>
          </Show>

          {/* Month-year segmented masonry. Segments are keyed by month and
              columns by position, so appending a page or deleting photos keeps
              the existing card and image elements instead of rebuilding them. */}
          <For each={segments()} keyed={(seg) => seg.key}>
            {(seg) => (
              <>
                <h2 class="photo-section-title">{seg().label}</h2>
                <div class="masonry-grid mx-auto">
                  <For each={columnsFor(seg().photos)} keyed={false}>
                    {(colPhotos) => (
                      <div class="masonry-column">
                        <For each={colPhotos()}>
                          {(photo) => (
                            <div
                              class="photo-card"
                              onClick={() => {
                                if (isSelectionMode()) {
                                  toggleSelection(photo.photograph_id);
                                } else {
                                  openPhoto(photo.photograph_id);
                                }
                              }}
                              title={photo.photograph_comments}
                              role="button"
                              tabindex={0}
                              onKeyDown={(event) => {
                                if (event.key !== "Enter" && event.key !== " ") {
                                  return;
                                }
                                event.preventDefault();
                                if (isSelectionMode()) {
                                  toggleSelection(photo.photograph_id);
                                } else {
                                  openPhoto(photo.photograph_id);
                                }
                              }}
                            >
                              <img
                                src={
                                  photo.photograph_thumbnail_link ||
                                  photo.photograph_link
                                }
                                alt={photo.photograph_comments}
                                class="photo-thumbnail"
                                loading="lazy"
                                decoding="async"
                              />
                              <Show when={isSelectionMode()}>
                                <div
                                  class={[
                                    "absolute inset-0 transition-all z-10",
                                    selectedForDeletion().has(
                                      photo.photograph_id,
                                    )
                                      ? "ring-4 ring-danger ring-inset bg-black/20"
                                      : "hover:bg-black/10",
                                  ]}
                                >
                                  <div
                                    class={[
                                      "absolute top-2 end-2 w-6 h-6 rounded-full border-2 border-white flex items-center justify-center",
                                      selectedForDeletion().has(
                                        photo.photograph_id,
                                      )
                                        ? "bg-danger"
                                        : "bg-black/40",
                                    ]}
                                  >
                                    <Show
                                      when={selectedForDeletion().has(
                                        photo.photograph_id,
                                      )}
                                    >
                                      <span class="text-white text-xs font-bold">
                                        ✓
                                      </span>
                                    </Show>
                                  </div>
                                </div>
                              </Show>
                              {/* View / vote summary, bottom-left, outside the pic */}
                              <div class="photo-meta">
                                <span
                                  class="pm-item"
                                  title={t("common.views")}
                                >
                                  <span aria-hidden="true">👁</span>
                                  {photo.photograph_view_count}
                                </span>
                                <span
                                  class="pm-item"
                                  title={t("blog.vote.upvote")}
                                >
                                  <span aria-hidden="true">▲</span>
                                  {netVotes(photo)}
                                </span>
                              </div>
                            </div>
                          )}
                        </For>
                      </div>
                    )}
                  </For>
                </div>
              </>
            )}
          </For>

          {/* Loading / Sentinel */}
          <div id="scroll-sentinel" class="h-10 w-full flex justify-center p-4">
            <Show when={loading() && photos().length > 0}>
              <span class={pageStyles.muted}>{t("photos.loading_more")}</span>
            </Show>
            <Show when={!hasMore() && photos().length > 0}>
              <span class={pageStyles.muted}>{t("photos.no_more")}</span>
            </Show>
          </div>
        </div>
      </main>

      {/* Param child route (/photographs/:photograph_id) renders nothing; it
          only keeps this page mounted while the detail modal is open. */}
      {props.children}


      {/* Upload Modal */}
      <Show when={showUpload()}>
        <MobileDialog
          onClose={() => setShowUpload(false)}
          overlayClass="modal-overlay"
          panelClass="modal-content upload-modal p-6"
          ariaLabel={t("photos.batch_upload_title")}
        >
          <Loading
            fallback={<p class={pageStyles.muted}>{t("common.loading")}</p>}
          >
            <BatchUploadFields
              submitting={uploading()}
              progress={uploadProgress()}
              onSubmit={handleBatchUpload}
              onCancel={() => setShowUpload(false)}
            />
          </Loading>
        </MobileDialog>
      </Show>

      <Show when={showProcessing()}>
        <Loading fallback={null}>
          <ProcessingModal
            show={true}
            onClose={() => setShowProcessing(false)}
          />
        </Loading>
      </Show>

      {/* Details Modal */}
      <Show when={selectedPhoto()}>
        <MobileDialog
          onClose={closePhoto}
          overlayClass="modal-overlay"
          panelClass="modal-content details-modal"
          ariaLabel={t("page.photographs.title")}
          initialFocusSelector="[data-photo-close]"
        >
            <button
              data-photo-close
              type="button"
              onClick={() => closePhoto()}
              class="details-close-button absolute top-4 end-4 z-10 p-2 bg-black/50 text-white rounded-full hover:bg-black/70"
              aria-label={t("common.close")}
            >
              ✕
            </button>
            <div
              class="details-image-container"
              onTouchStart={(event) => {
                detailTouchStartX = event.touches[0]?.clientX ?? 0;
                detailTouchStartY = event.touches[0]?.clientY ?? 0;
              }}
              onTouchEnd={(event) => {
                const touch = event.changedTouches[0];
                const deltaX = (touch?.clientX ?? 0) - detailTouchStartX;
                const deltaY = (touch?.clientY ?? 0) - detailTouchStartY;
                if (Math.abs(deltaX) < 48 || Math.abs(deltaX) <= Math.abs(deltaY)) {
                  return;
                }
                // Swiping toward the reading end advances; right-to-left reverses the screen direction.
                const towardStart = document.documentElement.dir === "rtl" ? deltaX < 0 : deltaX > 0;
                void navigatePhoto(towardStart ? "prev" : "next");
              }}
            >
              {/* --- PREV BUTTON --- */}
              <Show when={selectedIndex() > 0}>
                <button
                  onClick={(e) => {
                    e.stopPropagation();
                    navigatePhoto("prev");
                  }}
                  class="nav-btn absolute start-4 top-1/2 -translate-y-1/2 p-3 bg-black/50 hover:bg-black/70 text-white rounded-full z-20 backdrop-blur-sm transition-all hover:scale-110"
                  title={t("photos.previous")}
                >
                  <svg
                    xmlns="http://www.w3.org/2000/svg"
                    fill="none"
                    viewBox="0 0 24 24"
                    stroke-width="2"
                    stroke="currentColor"
                    class="w-6 h-6 rtl:-scale-x-100"
                  >
                    <path
                      stroke-linecap="round"
                      stroke-linejoin="round"
                      d="M15.75 19.5L8.25 12l7.5-7.5"
                    />
                  </svg>
                </button>
              </Show>

              <PhotoStageImage
                src={selectedPhoto()!.photograph_link}
                alt={selectedPhoto()!.photograph_comments}
                neighbors={neighborLinks()}
              />

              {/* --- NEXT BUTTON --- */}
              <Show
                when={
                  // The next photograph may still be on a page not loaded yet.
                  selectedIndex() < photos().length - 1 || hasMore()
                }
              >
                <button
                  onClick={(e) => {
                    e.stopPropagation();
                    navigatePhoto("next");
                  }}
                  class="nav-btn absolute end-4 top-1/2 -translate-y-1/2 p-3 bg-black/50 hover:bg-black/70 text-white rounded-full z-20 backdrop-blur-sm transition-all hover:scale-110"
                  title={t("photos.next")}
                >
                  {/* Optional: Show spinner if loading next page while hovering next button */}
                  <Show
                    when={
                      loading() && selectedIndex() === photos().length - 1
                    }
                    fallback={
                      <svg
                        xmlns="http://www.w3.org/2000/svg"
                        fill="none"
                        viewBox="0 0 24 24"
                        stroke-width="2"
                        stroke="currentColor"
                        class="w-6 h-6 rtl:-scale-x-100"
                      >
                        <path
                          stroke-linecap="round"
                          stroke-linejoin="round"
                          d="M8.25 4.5l7.5 7.5-7.5 7.5"
                        />
                      </svg>
                    }
                  >
                    {/* Small Loading Spinner Icon */}
                    <svg
                      class="animate-spin w-6 h-6 text-white"
                      xmlns="http://www.w3.org/2000/svg"
                      fill="none"
                      viewBox="0 0 24 24"
                    >
                      <circle
                        class="opacity-25"
                        cx="12"
                        cy="12"
                        r="10"
                        stroke="currentColor"
                        stroke-width="4"
                      />
                      <path
                        class="opacity-75"
                        fill="currentColor"
                        d="M4 12a8 8 0 018-8V0C5.373 0 0 5.373 0 12h4z"
                      />
                    </svg>
                  </Show>
                </button>
              </Show>

              {/* Open original / View image */}
              <a
                href={selectedPhoto()!.photograph_link}
                target="_blank"
                rel="noopener noreferrer"
                class="nav-btn absolute top-4 end-4 p-2 bg-black/40 hover:bg-black/60 text-white rounded-full backdrop-blur-sm transition-colors"
                title={t("photos.open_original")}
                aria-label={t("photos.open_original_aria")}
              >
                {/* External link icon */}
                <svg
                  xmlns="http://www.w3.org/2000/svg"
                  fill="none"
                  viewBox="0 0 24 24"
                  stroke-width="2"
                  stroke="currentColor"
                  class="w-6 h-6"
                >
                  <path
                    stroke-linecap="round"
                    stroke-linejoin="round"
                    d="M13.5 6H18m0 0v4.5M18 6l-7.5 7.5"
                  />
                  <path
                    stroke-linecap="round"
                    stroke-linejoin="round"
                    d="M10.5 6H7.5A1.5 1.5 0 006 7.5v9A1.5 1.5 0 007.5 18h9a1.5 1.5 0 001.5-1.5V13.5"
                  />
                </svg>
              </a>
            </div>
            <div class="details-info bg-surface">
              <div>
                <h3 class="text-lg font-bold text-ink">
                  {t("photos.comments")}
                </h3>
                <p dir="auto" class="text-ink-muted mt-1 whitespace-pre-wrap">
                  {selectedPhoto()!.photograph_comments}
                </p>
              </div>

              <div>
                <h3 class="text-sm font-bold text-ink-muted uppercase tracking-wide">
                  {t("photos.taken_at")}
                </h3>
                <p class="text-ink">
                  {selectedPhoto()!.photograph_shot_at ? (
                    // Browser-formatted dates are left-to-right runs; isolate them so
                    // the comma and time stay in order inside a right-to-left line.
                    <span dir="ltr" class="inline-block">
                      {formatCaptureTime(
                        selectedPhoto()!.photograph_shot_at!,
                        locale(),
                      )}
                    </span>
                  ) : (
                    t("common.unknown_date")
                  )}
                </p>
              </div>

              <div>
                <h3 class="text-sm font-bold text-ink-muted uppercase tracking-wide">
                  {t("geo.coordinates")}
                </h3>
                <p class="font-mono text-sm text-ink">
                  <span dir="ltr" class="inline-block">
                    {selectedPhoto()!.photograph_lat.toFixed(6)},{" "}
                    {selectedPhoto()!.photograph_lon.toFixed(6)}
                  </span>
                </p>
              </div>

              <div>
                <div class="flex items-center justify-between">
                  <h3 class="text-sm font-bold text-ink-muted uppercase tracking-wide">
                    {t("photos.location_map")}
                  </h3>
                  <div class="relative">
                    <button
                      onClick={() => setShowMapLinks(!showMapLinks())}
                      class="p-1.5 text-ink-muted hover:text-ink hover:bg-surface-2 rounded-sm transition-colors"
                      title={t("photos.open_external_map")}
                    >
                      <svg
                        xmlns="http://www.w3.org/2000/svg"
                        fill="none"
                        viewBox="0 0 24 24"
                        stroke-width="1.5"
                        stroke="currentColor"
                        class="w-5 h-5"
                      >
                        <path
                          stroke-linecap="round"
                          stroke-linejoin="round"
                          d="M13.5 6H5.25A2.25 2.25 0 003 8.25v10.5A2.25 2.25 0 005.25 21h10.5A2.25 2.25 0 0018 18.75V10.5m-10.5 6L21 3m0 0h-5.25M21 3v5.25"
                        />
                      </svg>
                    </button>
                    <Show when={showMapLinks()}>
                      <div class="absolute end-0 top-full mt-1 bg-surface border border-line rounded-sm shadow-lg z-50 min-w-40 py-1">
                        <a
                          href={getGoogleMapsUrl(
                            selectedPhoto()!.photograph_lat,
                            selectedPhoto()!.photograph_lon,
                          )}
                          target="_blank"
                          rel="noopener noreferrer"
                          class="flex items-center gap-2 px-3 py-2 text-sm text-ink hover:bg-surface-2 transition-colors"
                          onClick={() => setShowMapLinks(false)}
                        >
                          <span>Google Maps</span>
                        </a>
                        <a
                          href={getGoogleEarthUrl(
                            selectedPhoto()!.photograph_lat,
                            selectedPhoto()!.photograph_lon,
                          )}
                          target="_blank"
                          rel="noopener noreferrer"
                          class="flex items-center gap-2 px-3 py-2 text-sm text-ink hover:bg-surface-2 transition-colors"
                          onClick={() => setShowMapLinks(false)}
                        >
                          <span>Google Earth</span>
                        </a>
                        <a
                          href={getOpenStreetMapUrl(
                            selectedPhoto()!.photograph_lat,
                            selectedPhoto()!.photograph_lon,
                          )}
                          target="_blank"
                          rel="noopener noreferrer"
                          class="flex items-center gap-2 px-3 py-2 text-sm text-ink hover:bg-surface-2 transition-colors"
                          onClick={() => setShowMapLinks(false)}
                        >
                          <span>OpenStreetMap</span>
                        </a>
                      </div>
                    </Show>
                  </div>
                </div>
                <div class="mt-2 h-50 rounded-sm overflow-hidden relative">
                  <Loading fallback={<div class="map-container bg-surface-2" />}>
                    <PhotographMap
                      lat={selectedPhoto()!.photograph_lat}
                      lon={selectedPhoto()!.photograph_lon}
                    />
                  </Loading>
                </div>
              </div>

              <PhotographSocial
                photographId={selectedPhoto()!.photograph_id}
                detail={coldDetail() ?? undefined}
              />
            </div>
        </MobileDialog>
      </Show>
    </>
  );
}
