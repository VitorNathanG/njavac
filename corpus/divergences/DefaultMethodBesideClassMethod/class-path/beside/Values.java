package beside;

public class Values {
    public static class Base {
        public String name(Object value) {
            return "class";
        }
    }

    public interface Named<T> {
        default Object name(T value) {
            return "interface";
        }
    }

    static class Both extends Base implements Named<String> {}

    public static class Hold<T extends Base> {
        private final T value;

        Hold(T value) {
            this.value = value;
        }

        public T get() {
            return value;
        }
    }

    public static Hold<? extends Named<String>> named() {
        return new Hold<Both>(new Both());
    }
}
