import { invoke } from "@tauri-apps/api/core";
import { useState } from "react";
import "./App.css";

interface WorkshopGameContent {
  appId: string;
  libraryPath: string;
  workshopIds: string[];
}

function App() {
  const [results, setResults] = useState<WorkshopGameContent[] | null>(null);
  const [isScanning, setIsScanning] = useState(false);
  const [error, setError] = useState<string | null>(null);

  async function handleScan() {
    setIsScanning(true);
    setError(null);
    try {
      const data = await invoke<WorkshopGameContent[]>("scan_workshop_contents");
      setResults(data);
    } catch (err) {
      setError(typeof err === "string" ? err : String(err));
    } finally {
      setIsScanning(false);
    }
  }

  return (
    <main className="container">
      <button type="button" onClick={handleScan} disabled={isScanning}>
        {isScanning ? "Scanning..." : "Select a game"}
      </button>

      {error && <p className="error">{error}</p>}

      {results !== null && (
        <section className="results">
          {results.length === 0 ? (
            <p className="status">
              No SteamLibrary\steamapps workshop contents found on drives C:–Z:.
            </p>
          ) : (
            results.map((game) => (
              <div key={`${game.libraryPath}-${game.appId}`} className="game-group">
                <h2>App ID: {game.appId}</h2>
                <p className="library-path">{game.libraryPath}</p>
                <ul className="workshop-list">
                  {game.workshopIds.map((id) => (
                    <li key={id}>{id}</li>
                  ))}
                </ul>
              </div>
            ))
          )}
        </section>
      )}
    </main>
  );
}

export default App;
