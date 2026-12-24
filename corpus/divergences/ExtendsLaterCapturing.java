public class ExtendsLaterCapturing {
    static void run(int captured) {
        class Outer {
            int read() {
                return new Late() {
                }.value();
            }

            class Late extends Outer {
                int value() {
                    return captured;
                }
            }
        }
        System.out.println(new Outer().read());
    }

    public static void main(String[] args) {
        run(5);
    }
}
