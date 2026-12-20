import { createRoot } from "react-dom/client";

import "@fontsource/red-hat-text/600.css";
import "@fontsource/red-hat-text/700.css";
import "@fontsource/radio-canada-big/400.css";
import "@fontsource/radio-canada-big/500.css";
import "@fontsource/radio-canada-big/600.css";
import "@fontsource/source-code-pro/500.css";

import App from "./App";
import "./styles/app.css";

createRoot(document.getElementById("root")!).render(<App />);

// В WKWebView правый клик иначе показывает веб-меню. В поле оно нужно для «Вставить».
document.addEventListener("contextmenu", (event) => {
  if (!(event.target instanceof HTMLInputElement)) event.preventDefault();
});

// Кольцо фокуса показывается только при работе клавиатурой: браузер рисует его и вокруг
// кнопки диалога, получившей фокус программно, поэтому включаем его только после Tab.
const root = document.documentElement;
root.addEventListener("pointerdown", () => (root.dataset.input = "mouse"));
root.addEventListener("keydown", (event) => {
  if (event.key === "Tab") root.dataset.input = "keyboard";
});
