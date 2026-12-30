package tables;

public class HeldActions<T extends Runnable & Comparable<String>> extends Held<T> {
    /** The value and the element of the array are no {@code Runnable}. */
    @SuppressWarnings("unchecked")
    public static HeldActions<?> wrong() {
        HeldActions<?> actions = new HeldActions<>();
        Held<Object> held = (Held<Object>) (Held<?>) actions;
        held.value = "text";
        held.items = new Object[] {"text"};
        return actions;
    }
}
