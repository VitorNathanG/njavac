public class LocalClassWithoutVariable {
    static void run(int captured) {
        class Local {
            int read() {
                return captured;
            }
        }
        class Around {
            static class Fixed extends Local { // error: NJS1001
            }
        }
        System.out.println(new Around.Fixed().read());
    }

    public static void main(String[] args) {
        run(1);
    }
}
