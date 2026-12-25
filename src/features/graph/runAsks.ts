/**
 * The graph's questions to the core about runs (`graph_run`), as a base class of the graph's
 * view: one ask on its way at a time, at most one waiting, which a newer ask replaces; an
 * answer from another graph than the one in place is not taken, and when it is still the
 * newest ask it is asked again in the view's graph (for a newer graph, once the view has
 * it). The run's ids are made into a set once per run (`runSet`), which
 * each frame tests its rows against; no method here runs on every frame (a frame that finds
 * the selected row calls `speakRun` once, and only while a run is held).
 */
import { commands, type GraphRow, type GraphRun, type RepoId, type RunTo } from "../../ipc/bindings";
import { CAPPED, far, idsOf, runOf, sameRun, selectedText, shorter, type Run } from "./run";

/**
 * A question to the core about a run: from `anchor` toward `to`. `extend`: the person moved
 * the far end (a Shift+click, a sweep); `key`: by Shift+Up or Shift+Down (the far end is
 * scrolled into view); `renew`: the graph was read again with the run selected. `epoch` is
 * the view's when asked: an answer to an ask made before the run was last dropped is not taken.
 */
type Ask = {
  anchor: string;
  to: RunTo;
  why: "extend" | "key" | "renew";
  epoch: number;
};

/**
 * The run held and the asks about it; `GraphView` extends it and supplies the abstract
 * members. Its fields are set inside the view's `super()`, before any field of the view
 * exists, so it has no constructor and none of its members reads an abstract one while the
 * view is built; its methods run on the view's events and answers only.
 */
export abstract class RunAsks {
  /** The tab asked about. */
  protected abstract readonly id: RepoId;
  /** The owner's `onRun` and the live region, as the view holds them now. */
  protected abstract readonly hooks: { current: { onRun?: (run: Run | null) => void; onLive: (text: string) => void } };
  /** The generation of the graph in place; an answer of another is not taken as is. */
  protected abstract readonly generation: number;
  /** Rows of the graph in place known final. */
  protected abstract readonly known: number;
  /** Whether the walk of the graph in place has ended. */
  protected abstract readonly complete: boolean;
  /** The anchor: every ask goes from it, and an answer for another anchor is not taken. */
  protected abstract readonly selectedOid: string | null;
  /** The anchor's row in the graph in place; -1 while unknown. */
  protected abstract readonly selectedIndex: number;
  /** The anchor's row as last found, said when the run goes. */
  protected abstract readonly selectedRow: GraphRow | null;
  /** Set once the view is disposed: nothing is asked or taken after. */
  protected abstract readonly disposed: boolean;
  /** Asks the view for a frame. */
  protected abstract schedule(): void;
  /** Asks the view to read the graph's length (to follow a newer graph). */
  protected abstract refresh(): void;
  /** Hands an error to the owner. */
  protected abstract report(e: unknown): void;
  /** Scrolls row `index` of the graph in place into view. */
  protected abstract scrollIntoView(index: number): void;
  /** What a screen reader hears of a selected row. */
  protected abstract spoken(row: GraphRow): string;

  /** The selected run, anchored at `selectedOid`; null when one commit or none is selected. */
  protected run: Run | null = null;
  /** The run's ids, built when the run changes: what a frame tests its rows against. */
  protected runSet: Set<string> | null = null;
  /*
   * Which ask counts. `ask`, `sendNext`, `answered`, `apply`, `extendByKey` and `forgetAsks`
   * keep these four true:
   * 1. At most one ask is on its way (`asking`), at most one waits (`nextAsk`) and at most one is
   *    undecided (`undecided`); an undecided ask and a waiting one never both exist (the waiting
   *    one is newer and replaces it).
   * 2. The newest ask made (`newest`) always wins. An answer to any other ask may show progress
   *    (a final run from an older move of a sweep is painted) but is never recorded as
   *    undecided, never sent again, and never replaces what a newer ask's answer gave.
   * 3. A renew is not the person's ask: one made by the person while a renew waits, is on its
   *    way or is undecided replaces it for good (an answer to a renew not newest is not taken),
   *    and `renewing` ends when the person's ask is final.
   * 4. Nothing ends with an ask undecided or a renew pending and nothing on its way, nothing
   *    waiting and no progress event to come: every exit (an answer, a discarded answer, a
   *    failure, a shorter run by key, `forgetAsks`) leaves something that will ask, or nothing.
   *    A waiting ask goes out when the one on its way answers, or, held for a newer graph, once
   *    the view has that graph; if reading that graph's length fails, it goes out only with the
   *    next ask or graph event, and nothing promises one.
   */
  /** A `graph_run` is on its way. */
  protected asking = false;
  /** The newest ask made since asks were last forgotten; null when none. */
  private newest: Ask | null = null;
  /** The ask sent when the one on its way has answered; a newer ask replaces it. */
  protected nextAsk: Ask | null = null;
  /** An answer came from this newer graph: nothing is asked until the view has it (-1: none). */
  protected askAfter = -1;
  /**
   * The ask last answered by a walk not yet complete with fewer than two commits, which decides
   * nothing (its commits may not have rows yet), and the view's graph when it answered: asked
   * again once that graph's walk has gone further or another graph is in place. A newer ask
   * replaces it. Null when none.
   */
  protected undecided: { q: Ask; generation: number; known: number } | null = null;
  /** The renew failed and was asked again once: a second failure does not ask again. */
  protected renewRetried = false;
  /** Moves on whenever the run is dropped: answers to asks made before are not taken. */
  private askEpoch = 0;
  /** The generation the run's rows are of; -1 when not known. A row number is used only in it. */
  private runGeneration = -1;
  /**
   * The graph was read again with the run held, and no answer in it is taken yet: the run is
   * asked for in it, and asked again while the answer decides nothing (see `undecided`). Until
   * then the run stays held and drawn by its ids, and the owner is told nothing.
   */
  protected renewing = false;
  /** The Shift+arrow ask on its way or waiting; null when none. */
  private keyAsk: Ask | null = null;
  /** Shift+arrows pressed while `keyAsk` was on its way, in order (1: Down, -1: Up). */
  private readonly keySteps: (1 | -1)[] = [];

  /** Holds `run`, whose rows are of graph `generation`. */
  protected holdRun(run: Run | null, generation: number) {
    this.runGeneration = run === null ? -1 : generation;
    if (sameRun(run, this.run) && run !== null) {
      // The same commits (rows renewed): the frame's set stays.
      this.run = run;
      return;
    }
    this.run = run;
    this.runSet = run && new Set(idsOf(run));
    this.schedule();
  }

  /** The person's run (rows of graph `generation`): held, drawn, and told to the owner. */
  private takeRun(run: Run | null, generation = this.generation) {
    if (run === this.run) return;
    this.holdRun(run, generation);
    this.hooks.current.onRun?.(run);
  }

  /** No answer to an ask made before is taken, no waiting ask is sent, and no Shift+arrow pressed meanwhile acts. */
  protected forgetAsks() {
    this.askEpoch++;
    this.nextAsk = null;
    this.newest = null;
    this.undecided = null;
    this.renewing = false;
    this.keyAsk = null;
    this.keySteps.length = 0;
  }

  /** Back to the anchor alone (or nothing): no answer asked for before is taken. */
  protected dropRun() {
    this.forgetAsks();
    this.takeRun(null);
  }

  /** The row of the run's far end in the graph in place; -1 while its rows are of another graph. */
  protected farRow(run: Run): number {
    return this.runGeneration === this.generation ? far(run).row : -1;
  }

  /** Says the run in the live region, or the anchor once the run is gone. */
  protected speakRun() {
    const run = this.run;
    if (run) this.hooks.current.onLive(run.capped ? `${selectedText(run.commits.length)}. ${CAPPED}` : selectedText(run.commits.length));
    else this.hooks.current.onLive(this.selectedRow && this.selectedRow.oid === this.selectedOid ? this.spoken(this.selectedRow) : "");
  }

  /** Asks the core for the run from the selected commit toward `to`; one ask on its way at a time, the newest waiting. */
  protected ask(to: RunTo, why: Ask["why"]): Ask | null {
    const anchor = this.selectedOid;
    if (anchor === null || this.disposed) return null;
    // A Shift+arrow ask still waiting, or undecided, is replaced: the steps pressed after it go with it.
    const waiting = this.nextAsk ?? this.undecided?.q;
    if (waiting !== undefined && waiting === this.keyAsk) {
      this.keyAsk = null;
      this.keySteps.length = 0;
    }
    this.undecided = null;
    const q: Ask = { anchor, to, why, epoch: this.askEpoch };
    this.nextAsk = q;
    this.newest = q;
    this.sendNext();
    return q;
  }

  /** Sends the waiting ask, when nothing is on its way and no newer graph is awaited; its answer or failure sends the next. */
  protected sendNext() {
    const q = this.nextAsk;
    if (q === null || this.asking || this.askAfter >= 0 || this.disposed) return;
    this.nextAsk = null;
    this.asking = true;
    commands.graphRun(this.id, q.anchor, q.to).then(
      (answer) => {
        this.asking = false;
        if (this.disposed) return;
        this.renewRetried = false;
        this.answered(q, answer);
        this.sendNext();
      },
      (e) => {
        this.asking = false;
        this.endKeyAsk(q);
        this.report(e);
        // A renew still pending (its own ask failed, or the person's that replaced it did) is
        // asked again once: with the walk complete no progress comes to ask it, and the run
        // would keep rows of another graph. A second failure leaves it to the next graph or
        // progress event.
        if (this.complete && !this.renewRetried && !this.disposed && this.renewIfIdle()) this.renewRetried = true;
        this.sendNext();
      },
    );
  }

  /** Asks for the run held in the graph in place, while one is still to be renewed and nothing else is asked; true when it asked. */
  protected renewIfIdle(): boolean {
    if (!this.renewing || !this.run || this.nextAsk !== null || this.undecided !== null || this.asking) return false;
    return this.ask({ Row: far(this.run).oid }, "renew") !== null;
  }

  /** Takes the core's answer to `q` under the four rules above: held, waited on, asked again, or dropped. */
  private answered(q: Ask, answer: GraphRun) {
    if (answer.generation !== this.generation) {
      const newer = answer.generation > this.generation;
      // The view follows the newer graph first: nothing is asked until it has it.
      if (newer) this.askAfter = answer.generation;
      // Rows of another graph: asked again in the view's, if nothing newer was asked.
      if (q.epoch === this.askEpoch && q === this.newest) this.nextAsk = q;
      else {
        this.endKeyAsk(q);
        // Overtaken by a shorter run: a renew pending is asked from the run now held.
        this.renewIfIdle();
      }
      if (newer) this.refresh();
      return;
    }
    if (q.epoch !== this.askEpoch || q.anchor !== this.selectedOid) {
      this.endKeyAsk(q);
      // A renew overtaken (by a shorter run) is asked again from the run now held.
      this.renewIfIdle();
      return;
    }
    const newest = q === this.newest;
    // A renew overtaken by the person's ask: that ask decides the run.
    if (q.why === "renew" && !newest) return;
    const run = runOf(q.anchor, answer);
    // An older ask's answer shows progress only when it is a run: no run, final or not, drops
    // nothing while the newer one waits.
    if (!newest && run === null) return this.endKeyAsk(q);
    if (run === null && !answer.complete) {
      // Fewer than two commits from a walk not yet complete decides nothing: what is held stays.
      // The newest ask goes again as the walk goes on (now, if the view already has it ended).
      if (this.complete) this.nextAsk = q;
      else this.undecided = { q, generation: this.generation, known: this.known };
      return;
    }
    // Final: a run found, whatever the walk (the rows it has are final), or less once it ended.
    this.renewing = false;
    if (q.why === "renew") {
      // The same commits keep the run (its rows renewed); anything else leaves the anchor alone.
      if (run !== null && this.run !== null && sameRun(run, this.run)) return this.takeRun(run);
      this.takeRun(null);
      this.speakRun();
      return;
    }
    this.takeRun(run);
    this.speakRun();
    const end = run ? far(run).row : this.selectedIndex;
    if (q.why === "key" && end >= 0) this.scrollIntoView(end);
    if (q === this.keyAsk) {
      // The steps pressed meanwhile act on the run this answer brought, one after another;
      // with a newer ask made since, they go: replayed, they would replace it.
      this.keyAsk = null;
      if (newest) while (this.keyAsk === null && this.keySteps.length > 0) this.extendByKey(this.keySteps.shift()!);
      else this.keySteps.length = 0;
    }
  }

  /** The Shift+arrow ask `q` will bring nothing: the steps pressed after it go too. */
  private endKeyAsk(q: Ask) {
    if (q !== this.keyAsk) return;
    this.keyAsk = null;
    this.keySteps.length = 0;
  }

  /** Shift+Down (1) or Shift+Up (-1): the far end one commit along the run's line, away from or toward the anchor. */
  protected extendByKey(step: 1 | -1) {
    // A step pressed while one is on its way acts on the run that one brings.
    if (this.keyAsk !== null) {
      this.keySteps.push(step);
      return;
    }
    const run = this.run;
    // With no run the far end is the anchor.
    const farAbove = run !== null && run.commits[0].oid !== run.anchor;
    if (run !== null && (step > 0) === farAbove) {
      // Toward the anchor: one fewer, without asking; an extension on its way is overtaken.
      const next = shorter(run);
      this.askEpoch++;
      this.nextAsk = null;
      this.undecided = null;
      // Its rows are the run's: of the same graph, or of none known.
      this.takeRun(next, this.runGeneration);
      this.speakRun();
      const index = next ? this.farRow(next) : this.selectedIndex;
      if (index >= 0) this.scrollIntoView(index);
      // A renew pending, with nothing on its way to ask it again, is asked from the run now held.
      this.renewIfIdle();
      return;
    }
    const end = run ? far(run).oid : this.selectedOid!;
    this.keyAsk = this.ask(step > 0 ? { Older: end } : { Newer: end }, "key");
  }
}
