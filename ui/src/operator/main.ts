import { mount } from "svelte";
import "../app.css";
import Operator from "./Operator.svelte";

mount(Operator, { target: document.getElementById("app")! });
