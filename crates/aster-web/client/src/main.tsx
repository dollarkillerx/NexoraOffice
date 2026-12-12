import { createRoot } from "react-dom/client";
import { App } from "./ui/App";
import "./styles.css";

// Earlier versions kept a made-up identity in the browser. Who a person is now comes from the server's
// session cookie, so that leftover is dropped.
try {
  window.localStorage.removeItem("aster.identity");
} catch {
  /* private mode */
}

const fake = new URLSearchParams(window.location.search).get("fake") === "1";
createRoot(document.getElementById("root")!).render(<App fake={fake} />);
