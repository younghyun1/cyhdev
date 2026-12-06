import { cleanup, fireEvent, render, screen, waitFor, within } from "@solidjs/testing-library";
import { flush } from "solid-js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import ProfileMenu from "../components/ProfileMenu";
import PublicNavigation from "../components/PublicNavigation";
import { EN_US_DEFAULT_TEXTS } from "../i18n/defaults/en-us";
import { setLocaleSignal, setTexts } from "../state/i18n";

const TEXT = EN_US_DEFAULT_TEXTS;

beforeEach(() => {
  setLocaleSignal("en-US");
  setTexts(TEXT);
});

afterEach(() => cleanup());

describe("profile menu", () => {
  it("takes focus on opening and moves between its items with the keyboard", async () => {
    render(() => <ProfileMenu onSelect={() => {}} onLogout={() => {}} />);
    const menu = screen.getByRole("menu");
    const [edit, logout] = within(menu).getAllByRole("menuitem");
    if (edit === undefined || logout === undefined) throw new Error("expected two menu items");
    await waitFor(() => expect(document.activeElement).toBe(edit));

    fireEvent.keyDown(edit, { key: "ArrowDown" });
    expect(document.activeElement).toBe(logout);
    fireEvent.keyDown(logout, { key: "ArrowDown" });
    expect(document.activeElement).toBe(edit);
    fireEvent.keyDown(edit, { key: "ArrowUp" });
    expect(document.activeElement).toBe(logout);
    fireEvent.keyDown(logout, { key: "Home" });
    expect(document.activeElement).toBe(edit);
    fireEvent.keyDown(edit, { key: "End" });
    expect(document.activeElement).toBe(logout);
  });

  it("reports the chosen item to the header", () => {
    const onSelect = vi.fn();
    const onLogout = vi.fn();
    render(() => <ProfileMenu onSelect={onSelect} onLogout={onLogout} />);
    const edit = screen.getByRole("menuitem", { name: TEXT["top_bar.profile.edit"] });
    // The test has no router; the link must not navigate the test document.
    edit.addEventListener("click", (event) => event.preventDefault());
    fireEvent.click(edit);
    expect(onSelect).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByRole("menuitem", { name: TEXT["top_bar.auth.logout"] }));
    expect(onLogout).toHaveBeenCalledTimes(1);
  });
});

describe("public navigation groups", () => {
  const group = (key: "top_bar.nav.about_group" | "top_bar.nav.community_group") =>
    screen.getByRole("button", { name: TEXT[key] });
  const aboutLink = () => screen.queryByRole("link", { name: TEXT["top_bar.nav.about"] });
  const forumLink = () => screen.queryByRole("link", { name: TEXT["top_bar.nav.forum"] });

  const mount = () =>
    render(() => (
      <>
        <ul>
          <PublicNavigation variant="desktop" isActive={() => false} />
        </ul>
        <button type="button">Elsewhere</button>
      </>
    ));

  const open = async (key: "top_bar.nav.about_group" | "top_bar.nav.community_group") => {
    fireEvent.click(group(key));
    flush();
    await waitFor(() => expect(group(key).getAttribute("aria-expanded")).toBe("true"));
  };

  it("closes on Escape and returns focus to the group's button", async () => {
    mount();
    await open("top_bar.nav.about_group");
    const link = aboutLink();
    if (link === null) throw new Error("expected the group's links");
    link.focus();
    fireEvent.keyDown(link, { key: "Escape" });
    await waitFor(() => expect(aboutLink()).toBeNull());
    expect(document.activeElement).toBe(group("top_bar.nav.about_group"));
    expect(group("top_bar.nav.about_group").getAttribute("aria-expanded")).toBe("false");
  });

  it("closes when focus moves past the group", async () => {
    mount();
    await open("top_bar.nav.about_group");
    const link = aboutLink();
    if (link === null) throw new Error("expected the group's links");
    fireEvent.focusOut(link, { relatedTarget: group("top_bar.nav.about_group") });
    flush();
    expect(aboutLink()).not.toBeNull();
    fireEvent.focusOut(link, { relatedTarget: screen.getByRole("button", { name: "Elsewhere" }) });
    await waitFor(() => expect(aboutLink()).toBeNull());
  });

  it("keeps one group open at a time, however the other button is activated", async () => {
    mount();
    await open("top_bar.nav.about_group");
    // A bare click, as assistive technology sends: no pointer press, no focus change.
    await open("top_bar.nav.community_group");
    await waitFor(() => expect(aboutLink()).toBeNull());
    expect(forumLink()).not.toBeNull();
    expect(group("top_bar.nav.about_group").getAttribute("aria-expanded")).toBe("false");

    // A pointer press on the other button closes the open group before the click reopens.
    fireEvent.pointerDown(group("top_bar.nav.about_group"));
    await open("top_bar.nav.about_group");
    await waitFor(() => expect(forumLink()).toBeNull());
    expect(aboutLink()).not.toBeNull();

    // Escape closes the group that is open now, not the one opened first.
    fireEvent.keyDown(document, { key: "Escape" });
    await waitFor(() => expect(aboutLink()).toBeNull());
    expect(document.activeElement).toBe(group("top_bar.nav.about_group"));
  });

  it("in the drawer, keeps the open group until a press on another item has become its click", async () => {
    const onNavigate = vi.fn();
    render(() => (
      <>
        <ul>
          <PublicNavigation variant="mobile" isActive={() => false} onNavigate={onNavigate} />
        </ul>
        <button type="button">Elsewhere</button>
      </>
    ));
    await open("top_bar.nav.about_group");
    const about = aboutLink();
    if (about === null) throw new Error("expected the group's links");
    const blog = screen.getByRole("link", { name: TEXT["top_bar.nav.blog"] });
    // A tap on the item below the open group: the press, focus moving to the
    // item as touch browsers do, and only then the click. Closing the group
    // earlier would move the item out from under the finger.
    fireEvent.pointerDown(blog);
    fireEvent.focusOut(about, { relatedTarget: blog });
    flush();
    expect(aboutLink()).not.toBeNull();
    blog.addEventListener("click", (event) => event.preventDefault());
    fireEvent.click(blog);
    await waitFor(() => expect(aboutLink()).toBeNull());
    expect(onNavigate).toHaveBeenCalledTimes(1);

    // Another group's button: the press leaves the open group, the click swaps them.
    await open("top_bar.nav.about_group");
    fireEvent.pointerDown(group("top_bar.nav.community_group"));
    flush();
    expect(aboutLink()).not.toBeNull();
    await open("top_bar.nav.community_group");
    await waitFor(() => expect(aboutLink()).toBeNull());
    expect(forumLink()).not.toBeNull();

    // A press outside the navigation still closes the group.
    fireEvent.pointerDown(screen.getByRole("button", { name: "Elsewhere" }));
    await waitFor(() => expect(forumLink()).toBeNull());
  });

  it("closes the group when one of its links is followed", async () => {
    const onNavigate = vi.fn();
    render(() => (
      <ul>
        <PublicNavigation variant="mobile" isActive={() => false} onNavigate={onNavigate} />
      </ul>
    ));
    await open("top_bar.nav.about_group");
    const link = aboutLink();
    if (link === null) throw new Error("expected the group's links");
    link.addEventListener("click", (event) => event.preventDefault());
    fireEvent.click(link);
    await waitFor(() => expect(aboutLink()).toBeNull());
    expect(onNavigate).toHaveBeenCalledTimes(1);
  });
});
