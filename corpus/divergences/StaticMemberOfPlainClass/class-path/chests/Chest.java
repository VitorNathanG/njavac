package chests;

public class Chest<T> extends Plain {
    public class Tray {
        public static class Tag<V> {
            public final V value;

            public Tag(V value) {
                this.value = value;
            }
        }
    }
}
