import { mount, signal, Text, View } from "@intacht/flow";
import { Window } from "@intacht/flow/desktop";
import { ContextMenu, MenuItem, Select, TextView } from "@intacht/flow/base";

// A context menu whose trigger holds a text view, and a select
// whose `testID` names its trigger.
function App() {
  const chose = signal("none");
  const value = signal("a");
  return (
    <View style={{ flex: 1, paddingTop: 40, gap: 8 }}>
      <ContextMenu
        trigger={
          <View>
            <TextView markdown="Hallo" />
          </View>
        }
      >
        <MenuItem onSelect={() => chose.set("delete")}>
          <Text>Delete message</Text>
        </MenuItem>
      </ContextMenu>
      <Text>{`chose: ${chose()}`}</Text>
      <Select
        testID="field-kind"
        value={value()}
        items={[
          { value: "a", title: "Alpha" },
          { value: "b", title: "Beta" },
        ]}
        onChange={(e) => value.set(e.value!)}
        trigger={
          <View style={{ height: 30 }}>
            <Text>{value() === "a" ? "Alpha" : "Beta"}</Text>
          </View>
        }
      />
      <Text>{`value: ${value()}`}</Text>
    </View>
  );
}

mount(() => <Window id="main">{App}</Window>);
