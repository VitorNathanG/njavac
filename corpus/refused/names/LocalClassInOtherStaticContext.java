public class LocalClassInOtherStaticContext {
    public static void main(String[] args) {
        class Local {
        }
        class Other {
            static Object create() {
                return new Local(); // error: NJS0001
            }
        }
        System.out.println(Other.create() != null);
    }
}
