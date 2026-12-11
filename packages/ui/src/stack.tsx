import type { JSX } from "@intacht/flow";
import { View } from "@intacht/flow";

/** A column, or a row when `direction` is `"row"`. */
export function Stack(props: { direction?: "row" | "column"; children?: JSX.Element }): JSX.Element {
  const axis = () => (props.direction === "row" ? "flex-row" : "flex-col");
  return <View class={`gap-3 ${axis()}`}>{props.children}</View>;
}
