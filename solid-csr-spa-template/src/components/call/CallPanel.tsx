import { For, Show, onSettled } from "solid-js";
import { pageStyles } from "../../styles/pageStyles";
import { useRtc } from "../../state/rtc";
import { CallControls } from "./CallControls";
import { VideoTile } from "./VideoTile";
import { t, tx } from "../../state/i18n";

/// Video grid + controls, shown above the message list in the full chat panel.
export function CallPanel() {
  const rtc = useRtc();
  const inCall = () =>
    rtc.callState() === "joining" || rtc.callState() === "in_call";

  // A call belongs to this panel: the only controls and the only media
  // elements live here. Without it the camera and microphone would keep
  // publishing with no way to mute or leave and no remote audio, for as long
  // as another page happened to keep the chat socket open. Leaving writes the
  // provider's call state, which Solid allows from a cleanup returned by
  // onSettled but not from this component's onCleanup; a call can only be
  // joined from controls that exist once the panel has settled.
  onSettled(() => () => rtc.leaveCall());

  return (
    <div class={pageStyles.callPanel}>
      <div class={pageStyles.callHeader}>
        <span class="text-sm font-semibold">{t("call.title")}</span>
        <Show when={rtc.participantCount() > 0}>
          <span class={pageStyles.callPill}>
            {tx("call.participants", { count: rtc.participantCount() })}
          </span>
        </Show>
      </div>

      <Show when={inCall()}>
        <div class={pageStyles.callGrid}>
          <VideoTile
            stream={rtc.localStream()}
            label={t("call.you")}
            profilePictureUrl={rtc.selfActor()?.user_profile_picture_url ?? null}
            countryFlag={rtc.selfActor()?.country_flag ?? null}
            micOn={rtc.micOn()}
            camOn={rtc.camOn()}
            muted={true}
          />
          {/* Keyed by participant, not by row object: the tile list is rebuilt
              on every roster or stream change, and rows keyed by identity
              would remount every video element each time, interrupting
              everyone's audio and video whenever one person mutes. */}
          <For each={rtc.remoteTiles()} keyed={(tile) => tile.streamId}>
            {(tile) => (
              <VideoTile
                stream={tile().stream}
                label={tile().participant.actor.display_name}
                profilePictureUrl={tile().participant.actor.user_profile_picture_url}
                countryFlag={tile().participant.actor.country_flag}
                micOn={tile().participant.mic_on}
                camOn={tile().participant.cam_on}
              />
            )}
          </For>
        </div>
      </Show>

      <Show when={rtc.callError()}>
        <div class={pageStyles.callError} dir="auto">{rtc.callError()}</div>
      </Show>

      <CallControls />
    </div>
  );
}
