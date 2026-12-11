import type { JSX } from "@intacht/flow";
import { View } from "@intacht/flow";

/** The root of a screen: safe area, theme background, page padding. */
export function Screen(props: { children?: JSX.Element }): JSX.Element {
  return (
    <View class="flex-1 gap-4 bg-background p-6 pt-[calc(env(safe-area-inset-top)+24px)] pr-[calc(env(safe-area-inset-right)+24px)] pb-[calc(env(safe-area-inset-bottom)+24px)] pl-[calc(env(safe-area-inset-left)+24px)]">
      {props.children}
    </View>
  );
}
