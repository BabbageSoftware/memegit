/**
 * An answer for a stand-in `commands.headOid`, for tests that mock the bindings by hand:
 * HEAD's commit id as the stand-in `refsList` would say it now (the branch HEAD is on, or
 * a detached HEAD; null when unborn), so the core's two reads never disagree in a test.
 *
 * It reads what `refsList` is set to answer (`mockResolvedValue`, `mockReturnValue`,
 * `mockImplementation`) without calling it, so a test that counts references reads still
 * counts only the reads the code made. An answer set with a `…Once` variant is not seen.
 *
 * Use, after the imports:
 *   commands.headOid.mockImplementation(headOidFromRefs(commands.refsList));
 */
import type { Mock } from "vitest";

type HeadRefs = { head: { Branch?: string; Detached?: string; Unborn?: string }; locals: { name: string; oid: string }[] };

export function headOidFromRefs(refsList: Mock) {
  return async (id: number): Promise<string | null> => {
    const refs = (await refsList.getMockImplementation()?.(id)) as HeadRefs | null | undefined;
    if (!refs) return null;
    const head = refs.head;
    if (head.Detached !== undefined) return head.Detached;
    if (head.Branch !== undefined) return refs.locals.find((b) => b.name === head.Branch)?.oid ?? null;
    return null;
  };
}
