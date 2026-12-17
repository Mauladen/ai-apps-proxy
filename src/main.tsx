import { createRoot } from "react-dom/client";

import App from "./App";
import "./styles/tokens.css";
import "./styles/app.css";

createRoot(document.getElementById("root")!).render(<App />);

// В WKWebView правый клик иначе показывает веб-меню. В поле оно нужно для «Вставить».
document.addEventListener("contextmenu", (event) => {
  if (!(event.target instanceof HTMLInputElement)) event.preventDefault();
});

// Кольцо фокуса показывается только при работе клавиатурой: браузер рисует его и вокруг
// кнопки, получившей фокус программно (диалог), а в оригинале его там нет.
const root = document.documentElement;
root.addEventListener("pointerdown", () => (root.dataset.input = "mouse"));
root.addEventListener("keydown", (event) => {
  if (event.key === "Tab") root.dataset.input = "keyboard";
});
