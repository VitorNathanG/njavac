public class CapturedInConstructor {
    static void run(int captured) {
        class Outer {
            Outer() {
                class Early extends Late { // javac: crash
                }
                System.out.println(new Early().read());
            }

            class Late {
                int read() {
                    class Reader {
                        int read() {
                            return captured;
                        }
                    }
                    return new Reader().read();
                }
            }
        }
        new Outer();
    }

    public static void main(String[] args) {
        run(3);
    }
}
