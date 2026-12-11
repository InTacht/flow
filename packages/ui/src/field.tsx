import type { JSX } from "@intacht/flow";
import { Text, View } from "@intacht/flow";
import { Input } from "@intacht/flow/base";

/** A labeled text field. `value` and `onChange` keep it controlled. */
export function Field(props: {
  label: string;
  value: string;
  onChange: (text: string) => void;
  placeholder?: string;
  testID?: string;
}): JSX.Element {
  return (
    <View class="gap-1">
      <Text class="text-sm font-medium text-muted-foreground">{props.label}</Text>
      <Input
        testID={props.testID}
        value={props.value}
        onChange={({ value }) => props.onChange(value)}
        placeholder={props.placeholder}
        class="rounded-(--radius) border border-input bg-background px-3 py-2 text-base text-foreground"
      />
    </View>
  );
}
