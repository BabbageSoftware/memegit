/**
 * The workspace's dialogs, each mounted only while open, and what a references read
 * withdraws of the menu and the dialog open (`withdrawn`): a menu or dialog keeps the subject
 * it was opened on, and goes when a read shows that subject gone.
 */
import type { Refs_Serialize, RepoId } from "../../ipc/bindings";
import type { DragSource, DropAt } from "../drag/drag";
import { flowOf, ready } from "../flow/flow";
import type { Run } from "../graph/run";
import type { CommitTarget, DialogRequest, Workbench } from "../refs/actions";
import { BranchDialog } from "../refs/BranchDialog";
import type { RefTarget } from "../refs/RefMenu";
import { StashDialog } from "../remotes/Toolbar";
import { lazyDialog } from "./lazyDialog";

// Each in its own chunk, loaded in the background after the first frame (`lazyDialog.tsx`).
const CreatePullDialog = lazyDialog(() => import("../pulls/CreatePullDialog").then((m) => m.default));
const PushDialog = lazyDialog(() => import("../remotes/PushDialog").then((m) => m.PushDialog));
const UpstreamDialog = lazyDialog(() => import("../remotes/UpstreamDialog").then((m) => m.UpstreamDialog));
const DeleteRemoteBranchDialog = lazyDialog(() => import("../remotes/DeleteRemoteBranchDialog").then((m) => m.DeleteRemoteBranchDialog));
const PublishDialog = lazyDialog(() => import("../github/NewRepositoryDialog").then((m) => m.PublishDialog));
const ForkDialog = lazyDialog(() => import("../github/ForkDialog").then((m) => m.default));
const FlowSetupDialog = lazyDialog(() => import("../flow/FlowSetupDialog").then((m) => m.FlowSetupDialog));
const AddRemoteDialog = lazyDialog(() => import("../remotes/AddRemoteDialog").then((m) => m.default));
const RebaseDialog = lazyDialog(() => import("../rebase/RebaseDialog").then((m) => m.RebaseDialog));
const NewWorktreeDialog = lazyDialog(() => import("../worktrees/NewWorktreeDialog").then((m) => m.NewWorktreeDialog));
const RemoveWorktreeDialog = lazyDialog(() => import("../worktrees/RemoveWorktreeDialog").then((m) => m.RemoveWorktreeDialog));
const FlowFinishDialog = lazyDialog(() => import("../flow/FlowFinishDialog").then((m) => m.FlowFinishDialog));
const FlowStartDialog = lazyDialog(() => import("../flow/FlowStartDialog").then((m) => m.FlowStartDialog));
const PriorityDialog = lazyDialog(() => import("../priority/PriorityDialog").then((m) => m.PriorityDialog));
const RemoteFieldDialog = lazyDialog(() => import("../remotes/RemoteFieldDialog").then((m) => m.RemoteFieldDialog));
const RemoveRemoteDialog = lazyDialog(() => import("../remotes/RemoveRemoteDialog").then((m) => m.RemoveRemoteDialog));

export type OpenMenu =
  | { kind: "Ref"; target: RefTarget; x: number; y: number }
  | { kind: "Commit"; commit: CommitTarget; x: number; y: number }
  | { kind: "Run"; run: Run; x: number; y: number }
  | { kind: "Drop"; source: DragSource; at: DropAt; x: number; y: number }
  /** The REMOTE heading's menu: `Publish to GitHub…`. */
  | { kind: "RemoteHeading"; x: number; y: number };

/** Whether reference `target` is still in `refs` as it was. */
function stillThere(target: RefTarget, refs: Refs_Serialize): boolean {
  switch (target.kind) {
    case "Local":
      return refs.locals.some((b) => b.name === target.name);
    case "Remote":
      return refs.remotes.some((r) => r.name === target.name);
    case "RemoteRepo":
      return refs.remote_names.includes(target.name);
    case "Tag":
      return refs.tags.some((t) => t.name === target.name);
    case "Stash":
      return refs.stashes[target.index]?.oid === target.oid;
    case "Worktree":
      return refs.worktrees.some((w) => w.path === target.path);
  }
}

/** Whether `menu` stays open over read `r`. */
function menuStays(m: OpenMenu, r: Refs_Serialize): boolean {
  const target = m.kind === "Ref" ? m.target : m.kind === "Drop" && m.source.kind === "Ref" ? m.source.target : null;
  // A drop on a branch goes with that branch too.
  const onto = m.kind === "Drop" && m.at.kind === "Branch" ? m.at.name : null;
  const ontoRemote = m.kind === "Drop" && m.at.kind === "RemoteBranch" ? m.at.name : null;
  return !(
    (target !== null && !stillThere(target, r)) ||
    (onto !== null && !r.locals.some((b) => b.name === onto)) ||
    (ontoRemote !== null && !r.remotes.some((b) => b.name === ontoRemote))
  );
}

/** Whether dialog `d` stays open over read `r`. */
function dialogStays(d: DialogRequest, r: Refs_Serialize): boolean {
  switch (d.kind) {
    case "RenameBranch":
      return r.locals.some((b) => b.name === d.name);
    // A worktree to remove that is no longer listed (removed elsewhere): its dialog goes.
    case "RemoveWorktree":
      return r.worktrees.some((w) => w.path === d.path);
    // A remote to rename, readdress, remove or fork that is no longer listed (renamed or removed elsewhere): its dialog goes.
    case "RenameRemote":
    case "RemoteAddress":
    case "RemoveRemote":
      return r.remote_names.includes(d.name);
    case "ForkGithub":
      return r.remote_names.includes(d.remote);
    // A push or an upstream whose branch is gone: its dialog goes. A remote branch to delete
    // that is gone or has moved since it was asked about: its dialog goes.
    case "Push": {
      const unbornHead = "Unborn" in r.head && r.head.Unborn !== undefined ? r.head.Unborn : null;
      return d.local === unbornHead || r.locals.some((b) => b.name === d.local);
    }
    case "SetUpstream":
      return r.locals.some((b) => b.name === d.branch);
    case "DeleteRemoteBranch":
      return r.remotes.find((b) => b.name === `${d.remote}/${d.name}`)?.oid === d.oid;
    // A start once git flow is no longer set up (changed elsewhere): its dialog goes.
    case "FlowStart":
      return ready(flowOf(r));
    // A finish whose branch is gone (finished, deleted or renamed elsewhere): its dialog goes.
    case "FlowFinish":
      return r.locals.some((b) => b.name === d.branch);
    default:
      return true;
  }
}

/**
 * What survives read `r` of the menu and the dialog open: each as it was (the same object),
 * or null when the read shows its subject gone.
 */
export function withdrawn(
  menu: OpenMenu | null,
  dialog: DialogRequest | null,
  r: Refs_Serialize,
): { menu: OpenMenu | null; dialog: DialogRequest | null } {
  return {
    menu: menu !== null && !menuStays(menu, r) ? null : menu,
    dialog: dialog !== null && !dialogStays(dialog, r) ? null : dialog,
  };
}

type Props = {
  bench: Workbench;
  repoId: RepoId;
  /** The repository's name, as its tab shows it. */
  name: string;
  dialog: DialogRequest | null;
  /** The newest references read; null before the first. */
  refs: Refs_Serialize | null;
  onClose: () => void;
};

/** The dialog open in the workspace, if any. */
export function WorkspaceDialogs({ bench, repoId, name, dialog, refs, onClose }: Props) {
  if (dialog === null) return null;
  switch (dialog.kind) {
    case "CreateBranch":
    case "RenameBranch":
      return <BranchDialog bench={bench} request={dialog} onClose={onClose} />;
    case "Stash":
      return <StashDialog bench={bench} onClose={onClose} />;
    case "AddRemote":
      return (
        <AddRemoteDialog
          bench={bench}
          taken={refs?.remote_names ?? []}
          onClose={onClose}
          onFork={(remote) => bench.openDialog({ kind: "ForkGithub", remote })}
        />
      );
    case "NewWorktree":
      return <NewWorktreeDialog bench={bench} branch={dialog.branch} onClose={onClose} />;
    case "RemoveWorktree":
      return <RemoveWorktreeDialog bench={bench} path={dialog.path} from={dialog.from} branch={dialog.branch} onClose={onClose} />;
    case "RenameRemote":
    case "RemoteAddress":
      return (
        <RemoteFieldDialog key={`${dialog.kind}:${dialog.name}`} bench={bench} name={dialog.name} what={dialog.kind === "RenameRemote" ? "Rename" : "Address"} onClose={onClose} />
      );
    case "RemoveRemote":
      return <RemoveRemoteDialog key={dialog.name} bench={bench} name={dialog.name} onClose={onClose} />;
    case "Push":
      return <PushDialog key={dialog.local} bench={bench} branch={dialog.branch} local={dialog.local} label={dialog.label} onClose={onClose} />;
    case "SetUpstream":
      return <UpstreamDialog key={dialog.branch} bench={bench} branch={dialog.branch} onClose={onClose} />;
    case "DeleteRemoteBranch":
      return <DeleteRemoteBranchDialog key={`${dialog.remote}/${dialog.name}`} bench={bench} remote={dialog.remote} name={dialog.name} oid={dialog.oid} onClose={onClose} />;
    case "PriorityBranches":
      return <PriorityDialog repoId={repoId} locals={refs?.locals ?? []} onClose={onClose} />;
    case "FlowSetup":
      return <FlowSetupDialog bench={bench} onClose={onClose} />;
    case "FlowStart":
      return <FlowStartDialog key={dialog.flow} bench={bench} flow={dialog.flow} onClose={onClose} />;
    case "FlowFinish":
      return <FlowFinishDialog key={dialog.branch} bench={bench} branch={dialog.branch} refs={refs} onClose={onClose} />;
    case "RebaseInteractive":
      return <RebaseDialog bench={bench} from={dialog.from} ontoName={dialog.ontoName} preset={dialog.preset} onClose={onClose} />;
    case "CreatePull":
      return <CreatePullDialog bench={bench} prepare={dialog.prepare} target={dialog.target} onClose={onClose} />;
    case "PublishGithub":
      return <PublishDialog bench={bench} name={name} onClose={onClose} />;
    case "ForkGithub":
      return <ForkDialog key={dialog.remote} bench={bench} remote={dialog.remote} onClose={onClose} />;
    default:
      return null;
  }
}
