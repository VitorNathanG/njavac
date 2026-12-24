public class StaticExtendsLocal {
    int value = 1;

    void run() {
        class Local {
            int read() {
                return value;
            }

            static class Fixed extends Local { // error: NJS0001
            }
        }
        System.out.println(new Local.Fixed().read());
    }

    public static void main(String[] args) {
        new StaticExtendsLocal().run();
    }
}
