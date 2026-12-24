public class CapturedInStaticClass {
    int own = 1000;

    static int run(int first, long second, int depth) {
        class Reader {
            int read() {
                return first;
            }

            long both() {
                return first + second;
            }
        }
        class Around {
            static class Fixed {
                final int start;
                final Reader early = new Reader();

                Fixed(int start) {
                    this.start = start;
                }

                Fixed() {
                    this(new Reader().read() * 2);
                }

                int sum() {
                    int first = 7;
                    class Adding extends Reader {
                        int read() {
                            return super.read() + first;
                        }
                    }
                    return start + early.read() + new Adding().read();
                }

                class Inner {
                    long value() {
                        return new Reader().both() + start;
                    }
                }

                static class Factory {
                    static Factory make() {
                        return new Factory();
                    }

                    public String toString() {
                        return "factory";
                    }
                }
            }

            static class Extending extends Reader {
                String seen = show();

                String show() {
                    return "extending " + new Reader().both() + read();
                }
            }

            Fixed fixed() {
                return new Fixed(1);
            }
        }
        interface Holder {
            class Held {
                int read() {
                    return new Reader().read();
                }
            }
        }
        class User {
            int use() {
                return new Around().fixed().sum() + new Holder.Held().read();
            }
        }
        System.out.println(new Around.Fixed().sum() + " " + new Around().fixed().sum());
        System.out.println(new Around.Fixed(3).new Inner().value());
        System.out.println(Around.Fixed.Factory.make() + " " + new Around.Extending().seen);
        System.out.println(new Holder.Held().read() + " " + new User().use());
        Object body = new Around.Fixed(4) {
            public String toString() {
                return "body " + sum() + new Around.Fixed(5).sum();
            }
        };
        System.out.println(body);
        Object unnamed = new Object() {
            static class Named {
                public String toString() {
                    return "named " + new Reader().read();
                }
            }

            public String toString() {
                return new Named().toString();
            }
        };
        System.out.println(unnamed);
        return depth == 0 ? 0 : new Around.Fixed().sum() + run(first * 10, second, depth - 1);
    }

    int qualified(int added) {
        class Outer {
            class In {
                int value() {
                    return added + own;
                }
            }
        }
        class Around {
            static class Creating {
                int value(Outer outer) {
                    return outer.new In().value();
                }
            }

            static class Extending extends Outer.In {
                Extending(Outer outer) {
                    outer.super();
                }
            }
        }
        return new Around.Creating().value(new Outer()) + new Around.Extending(new Outer()).value();
    }

    public static void main(String[] args) {
        System.out.println(run(5, 1L << 33, 1));
        System.out.println(new CapturedInStaticClass().qualified(4));
    }
}
