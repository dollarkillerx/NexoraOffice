import { createRoot } from "react-dom/client";
import { App } from "./ui/App";
import "./styles.css";

const fake = new URLSearchParams(window.location.search).get("fake") === "1";
createRoot(document.getElementById("root")!).render(<App fake={fake} />);
