/**
 * Vitest's set-up for every test file: after each test the platform is macOS again, so a
 * test that injects Windows or Linux (`setOsForTests`) leaves nothing behind.
 */
import { afterEach } from "vitest";
import { setOsForTests } from "../platform";

afterEach(() => setOsForTests("macos"));
