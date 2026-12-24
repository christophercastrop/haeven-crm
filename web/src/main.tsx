import { Component, StrictMode, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { App } from "./App";
import "./index.css";

/** Un fallo inesperado nunca debe dejar la pantalla vacía. */
class Safety extends Component<{ children: ReactNode }, { broken: boolean }> {
  state = { broken: false };
  static getDerivedStateFromError() {
    return { broken: true };
  }
  render() {
    if (!this.state.broken) return this.props.children;
    return (
      <main role="alert" className="mx-auto max-w-md p-6 pt-24 text-center">
        <h1 className="font-display text-3xl">Algo ha fallado</h1>
        <p className="my-4 text-muted">Lo que ya estaba guardado sigue a salvo.</p>
        <button type="button" className="min-h-12 rounded-xl bg-gold px-6 font-semibold text-ink" onClick={() => location.reload()}>
          Recargar
        </button>
      </main>
    );
  }
}

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <Safety>
      <App />
    </Safety>
  </StrictMode>,
);
