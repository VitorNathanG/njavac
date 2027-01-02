package drawers;

public class Drawer<T> {
    public class Part<S> {
        private final S value;

        public Part(S value) {
            this.value = value;
        }

        public S value() {
            return value;
        }
    }

    public static class Texts extends Drawer<String> {}

    public static class Low<X> extends Texts {}
}
