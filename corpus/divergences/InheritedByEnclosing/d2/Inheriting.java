package d2;

public class Inheriting extends d1.Middle {
    public static class Nested {
        public static int sum() {
            return count + twenty();
        }
    }

    public static int inAnonymousClass() {
        return new Object() {
            int sum() {
                return count + twenty();
            }
        }.sum();
    }

    public static int inLocalClass() {
        class Local {
            int sum() {
                return count + twenty();
            }
        }
        return new Local().sum();
    }
}
