/**
 * The app's context as published to its followers (the palette): published again only when
 * the tabs, the active tab or the recent list change, its actions always the newest.
 */
import { act, cleanup, render } from "@testing-library/react";
import { afterEach, expect, test, vi } from "vitest";
import type { RepoInfo } from "../../ipc/bindings";
import { appContext, subscribeContext, useActionContext, useProvideApp, type AppContext } from "./context";

afterEach(cleanup);

const tab = (id: number): RepoInfo => ({ id, name: `r${id}`, path: `/r${id}` }) as RepoInfo;

let followerRenders = 0;
function Follower() {
  useActionContext();
  followerRenders++;
  return null;
}

/** Stands in for App: provides its context on every render, the palette below it. */
function Host({ tabs, activeId, recent, openRepo }: { tabs: RepoInfo[]; activeId: number | null; recent: string[]; openRepo: () => void }) {
  const ctx: AppContext = {
    tabs,
    activeId,
    recent,
    openRepo,
    initRepo: () => {},
    cloneRepo: () => {},
    openSettings: () => {},
    activateTab: () => {},
    closeTab: () => {},
    openRecent: () => {},
  };
  useProvideApp(ctx);
  return <Follower />;
}

test("a render of the app that changes none of its tabs renders the palette once, not twice", () => {
  const tabs = [tab(1), tab(2)];
  const recent = ["/r1"];
  const first = vi.fn();
  const { rerender } = render(<Host tabs={tabs} activeId={1} recent={recent} openRepo={first} />);
  const heard = vi.fn();
  const stop = subscribeContext(heard);
  followerRenders = 0;
  for (let i = 0; i < 5; i++) rerender(<Host tabs={tabs} activeId={1} recent={recent} openRepo={vi.fn()} />);
  expect(followerRenders / 5).toBe(1);
  expect(heard).not.toHaveBeenCalled();

  // The actions are the newest the app rendered with.
  const newest = vi.fn();
  rerender(<Host tabs={tabs} activeId={1} recent={recent} openRepo={newest} />);
  act(() => appContext()!.openRepo());
  expect(newest).toHaveBeenCalledTimes(1);
  expect(first).not.toHaveBeenCalled();

  // Another active tab, other tabs or another recent list are published, in order.
  rerender(<Host tabs={tabs} activeId={2} recent={recent} openRepo={newest} />);
  expect(appContext()!.activeId).toBe(2);
  const more = [...tabs, tab(3)];
  rerender(<Host tabs={more} activeId={2} recent={recent} openRepo={newest} />);
  expect(appContext()!.tabs).toBe(more);
  const recentNow = ["/r3"];
  rerender(<Host tabs={more} activeId={2} recent={recentNow} openRepo={newest} />);
  expect(appContext()!.recent).toBe(recentNow);
  expect(heard).toHaveBeenCalledTimes(3);
  stop();
});

test("a follower subscribing late reads the current context at once", () => {
  const tabs = [tab(1)];
  render(<Host tabs={tabs} activeId={1} recent={[]} openRepo={() => {}} />);
  expect(appContext()!.tabs).toBe(tabs);
  expect(appContext()!.activeId).toBe(1);
});
