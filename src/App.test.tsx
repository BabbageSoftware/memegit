import { render, screen } from "@testing-library/react";
import { expect, test, vi } from "vitest";

vi.mock("./ipc/bindings", () => ({
  commands: { appVersion: vi.fn().mockResolvedValue("9.8.7") },
}));

import App from "./App";

test("App renders the app name and version from app_version()", async () => {
  render(<App />);
  expect(screen.getByText("memegit")).toBeTruthy();
  expect(await screen.findByText("9.8.7")).toBeTruthy();
});
