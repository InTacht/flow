// The Photos list on its own: the entry of the scroll benchmarks (`flow
// test examples/play/Bench.tsx --trace` with the step
// `await app.scroll("id:photos", 3000)` on stdin, the `list_bench` test).
import { mount } from "@intacht/flow";
import { Window } from "@intacht/flow/desktop";
import { Photos } from "./demos/Photos";

mount(() => <Window id="main">{Photos}</Window>);
