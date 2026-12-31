package bounded;

/** Values whose type is a type variable with bounds that no object can have together. */
public class Values {
    public interface Named {
        default String name() {
            return "named";
        }
    }

    public static final class Plain {
        public int size() {
            return 5;
        }
    }

    public static class Both<T extends Plain & Named> {
        public T value;
    }

    public static Both<?> none() {
        return new Both<>();
    }

    /** An unchecked cast makes the value a `Plain` that is no `Named`. */
    public static Both<?> plain() {
        return plainOf(new Both<>());
    }

    @SuppressWarnings("unchecked")
    private static <T extends Plain & Named> Both<T> plainOf(Both<T> both) {
        both.value = (T) (Object) new Plain();
        return both;
    }
}
