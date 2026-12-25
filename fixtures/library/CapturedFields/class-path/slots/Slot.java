package slots;

public class Slot<T> {
    public static Slot<? extends CharSequence> shared = new Slot<>("shared");

    private static int uses;

    public T value;

    public Slot(T value) {
        this.value = value;
    }

    private static <U> Slot<U> of(U value) {
        uses++;
        return new Slot<>(value);
    }

    public static Slot<? super Integer> numbers() {
        return of(1);
    }

    public static Slot<? extends CharSequence> text() {
        return of("text");
    }

    public static Slot<? extends String> string() {
        return of("string");
    }

    public static Slot<? super Integer> none() {
        uses++;
        return null;
    }

    public static Slot<Integer> polluted() {
        Slot<?> slot = of("polluted");
        @SuppressWarnings("unchecked")
        Slot<Integer> result = (Slot<Integer>) slot;
        return result;
    }

    public static int uses() {
        return uses;
    }
}
