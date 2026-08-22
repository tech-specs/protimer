import { mount } from "svelte";
import { invoke } from "@tauri-apps/api/core";
import Display from "./Display.svelte";

const windowId =
  new URLSearchParams(location.search).get("window") ?? "display-?";

// A display that dies silently on a confidence monitor is a show-stopper;
// route page errors into the app log.
function report(message: string) {
  invoke("frontend_log", { windowId, message }).catch(() => {});
}
window.addEventListener("error", (e) => report(`error: ${e.message}`));
window.addEventListener("unhandledrejection", (e) =>
  report(`unhandled rejection: ${e.reason}`),
);

try {
  mount(Display, { target: document.getElementById("app")! });
} catch (e) {
  report(`mount failed: ${e}`);
}
