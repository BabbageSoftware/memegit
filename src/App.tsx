import { useEffect, useState } from "react";
import { commands } from "./ipc/bindings";

export default function App() {
  const [version, setVersion] = useState<string | null>(null);

  useEffect(() => {
    commands.appVersion().then(setVersion);
  }, []);

  return (
    <main className="flex h-screen flex-col items-center justify-center gap-1 bg-bg text-fg">
      <h1 className="text-2xl font-semibold">memegit</h1>
      {version && <p className="text-sm text-fg-muted">{version}</p>}
    </main>
  );
}
