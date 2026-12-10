import { render } from "solid-js/web";
import "./styles/theme-tokens.css";
import "./styles/app.css";
import App from "./App";

const root = document.getElementById("app");
if (root) {
  render(() => <App />, root);
}
