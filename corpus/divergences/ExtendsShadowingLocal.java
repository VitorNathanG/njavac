public class ExtendsShadowingLocal {
    static class Base {
        String name() {
            return "member";
        }
    }

    public static void main(String[] args) {
        class Base {
            String name() {
                return "local";
            }
        }
        {
            class Derived extends Base {
            }
            System.out.println(new Derived().name());
        }
    }
}
