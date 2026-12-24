public class InheritedMemberOfLocal {
    static void run(int captured) {
        class Base {
            class Member {
                int read() {
                    return captured;
                }
            }
        }
        class Derived extends Base {
            int read() {
                return new Member().read(); // javac: error
            }
        }
        System.out.println(new Derived().read());
    }

    public static void main(String[] args) {
        run(4);
    }
}
