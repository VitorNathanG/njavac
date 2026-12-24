public class AnonymousClassNumbers {
    static class Base {
        final int size;

        Base(int size) {
            this.size = size;
        }

        int sum() {
            return size;
        }
    }

    interface Checked {
        int value();

        static Checked positive(int value) {
            assert value > 0 : "not positive";
            return new Checked() {
                public int value() {
                    return value;
                }

                public String toString() {
                    return "value " + value;
                }
            };
        }
    }

    static Base nested(int start) {
        return new Base(new Base(start) {
            int sum() {
                return size + new Object() {
                    int more() {
                        return 10;
                    }
                }.more();
            }
        }.sum()) {
            int factor = 3;

            int sum() {
                return size * factor;
            }
        };
    }

    public static void main(String[] args) {
        System.out.println(nested(4).sum());
        System.out.println(Checked.positive(2));
        Object failing = new Base(new Base(1) {}.sum()) {
            public String toString() {
                return "" + size / (size - 1);
            }
        };
        System.out.println(failing);
    }
}
