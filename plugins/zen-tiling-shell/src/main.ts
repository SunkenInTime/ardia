import { events, host } from "./host";
import { shared, wire } from "./tiling";

wire(shared(), host, events);
