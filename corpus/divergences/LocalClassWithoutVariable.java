public class LocalClassWithoutVariable {
    static void run(int captured) {
        class Local {
            int read() {
                return captured;
            }
        }
        class Around {
            static class Fixed extends Local {
            }
        }
        System.out.println(new Around.Fixed().read());
    }

    public static void main(String[] args) {
        run(1);
    }
}
