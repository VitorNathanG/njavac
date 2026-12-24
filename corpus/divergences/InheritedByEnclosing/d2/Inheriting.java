package d2;

public class Inheriting extends d1.Middle {
    public static class Nested {
        public static int sum() {
            return count + twenty();
        }
    }
}
