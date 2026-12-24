public class LdcWidth {
    public static void main(String[] args) {
        long p = 100L;
        p += 101L; p += 102L; p += 103L; p += 104L; p += 105L; p += 106L; p += 107L; p += 108L;
        p += 109L; p += 110L; p += 111L; p += 112L; p += 113L; p += 114L; p += 115L; p += 116L;
        p += 117L; p += 118L; p += 119L; p += 120L; p += 121L; p += 122L; p += 123L; p += 124L;
        p += 125L; p += 126L; p += 127L; p += 128L; p += 129L; p += 130L; p += 131L; p += 132L;
        p += 133L; p += 134L; p += 135L; p += 136L; p += 137L; p += 138L; p += 139L; p += 140L;
        p += 141L; p += 142L; p += 143L; p += 144L; p += 145L; p += 146L; p += 147L; p += 148L;
        p += 149L; p += 150L; p += 151L; p += 152L; p += 153L; p += 154L; p += 155L; p += 156L;
        p += 157L; p += 158L; p += 159L; p += 160L; p += 161L; p += 162L; p += 163L; p += 164L;
        p += 165L; p += 166L; p += 167L; p += 168L; p += 169L; p += 170L; p += 171L; p += 172L;
        p += 173L; p += 174L; p += 175L; p += 176L; p += 177L; p += 178L; p += 179L; p += 180L;
        p += 181L; p += 182L; p += 183L; p += 184L; p += 185L; p += 186L; p += 187L; p += 188L;
        p += 189L; p += 190L; p += 191L; p += 192L; p += 193L; p += 194L; p += 195L; p += 196L;
        p += 197L; p += 198L; p += 199L; p += 200L; p += 201L; p += 202L; p += 203L; p += 204L;
        p += 205L; p += 206L; p += 207L; p += 208L; p += 209L; p += 210L; p += 211L; p += 212L;
        p += 213L; p += 214L; p += 215L; p += 216L; p += 217L; p += 218L; p += 219L; p += 220L;
        p += 221L; p += 222L; p += 223L;
        int i255 = 100000;
        float f256 = 3.5f;
        int i257 = 200000;
        System.out.println(p);
        System.out.println(i255);
        System.out.println(f256);
        System.out.println(i257);
        System.out.println("ldc_w_probe");
        System.out.println(LdcWidth.class);
    }
}
