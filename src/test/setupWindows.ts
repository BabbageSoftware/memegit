/**
 * Vitest's extra set-up for the DOM tests on Windows only (`vite.config.ts`): a `findBy…`
 * or `waitFor` waits up to 10 seconds instead of 1, since a lazily loaded chunk can take
 * that long to arrive there while every worker is busy.
 */
import { configure } from "@testing-library/dom";

configure({ asyncUtilTimeout: 10_000 });
