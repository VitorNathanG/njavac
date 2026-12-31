import chains.Chain;
import chains.Middle;

public class LowerBoundInChain {
    public static void main(String[] args) {
        // The type of `slot` names only the variable of the first value. `Integer` is below that of
        // `low`, and this one is below the first.
        Chain.integers().low.slot.put(5);
        Chain.integers().low().slot.self().put(5);
        (args.length == 0 ? Chain.integers().low.slot : null).put(5);
        Chain.integers().low.slot.all(Chain.list());
        Chain.take(Chain.integers().low.list());
        System.out.println(Chain.integers().low.slot.value = 5); // javac: error
        System.out.println(Chain.integers().low.slot.items[0] = 6);
        // The variable of `middle`, which has no lower bound, is between the two.
        Middle.texts().middle.last.value.slot.put(new Middle.Text());
        // No variable with a lower bound is in these expressions.
        Chain.integers().open.slot.put(5);
        Chain.integers().slot.put(5);
        Chain.take(Chain.integers().open.list());
    }
}
