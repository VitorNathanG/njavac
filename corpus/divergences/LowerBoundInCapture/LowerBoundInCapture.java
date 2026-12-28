import bounds.Day;
import bounds.Lists;
import bounds.Source;

public class LowerBoundInCapture {
    public static void main(String[] args) {
        // A `List<Integer>` is below the second type variable, whose bound names the first one.
        Source.integerLists().take(Source.integers());
        // No path leads to `Runnable`.
        Source.integerLists().run(Source.integers());
        // `List` is no supertype of the class `String`, so the value is cast.
        try {
            Source.text().lists().take("a");
        } catch (ClassCastException e) {
            System.out.println("argument");
        }
        // The type of the first argument has the type variables.
        try {
            Lists.pair(Source.text().lists().self(), "a");
        } catch (ClassCastException e) {
            System.out.println("argument of a static method");
        }
        Source.text().lists().take((String) null);
        // A `Day` is below the type variable, but is not the type variable.
        Source.days().take(new Day());
    }
}
