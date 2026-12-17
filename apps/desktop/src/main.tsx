import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "./index.css";
import App from "./App";
import { RewritePopupApp } from "./components/RewritePopupApp";

const params = new URLSearchParams(window.location.search);
const isRewritePopup = params.get("view") === "rewrite-popup";

createRoot(document.getElementById("root")!).render(
  <StrictMode>{isRewritePopup ? <RewritePopupApp /> : <App />}</StrictMode>
);
