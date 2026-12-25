// The Read screen: open any web page and see exactly what a chat gets from it.
// app.js calls Reader.init( me ) once it knows who is signed in.
const Reader = {
	url: "",
	cursor: null,
	method: "",

	// "" follows the site's rules, which is the automatic climb unless changed.
	methods: [ "" , "html" , "curl_cffi" , "lightpanda" , "playwright" , "playwright_firefox" , "playwright_webkit" , "patchright" , "camoucat" , "nodriver" , "zendriver" , "puppeteer" , "seleniumbase" , "desktop" , "ocr" , "live" ],

	init() {
		this.methods.forEach( ( name ) => Dom.get( "reader-method" ).append( Dom.el( "option" , { text: name || I18n.get( "reader.method_auto" ) , attrs: { value: name } } ) ) );
		Dom.show( Dom.get( "reader-panel" ) , true );
		Dom.onSubmit( Dom.get( "reader-form" ) , ( event ) => {
			event.preventDefault();
			return this.open();
		} );
		Dom.onSubmit( Dom.get( "search-form" ) , ( event ) => this.search( event ) );
		Dom.onPress( Dom.get( "reader-more" ) , () => this.more() );
		this.learned().catch( () => {} );
	},

	// Which methods work for which site, as the server has found out.
	async learned() {
		const { learned } = await Api.request( "/api/sites" );
		const list = Dom.get( "learned-list" );
		Dom.clear( list );
		learned.forEach( ( one ) => list.append( this.learnedRow( one ) ) );
		Dom.show( Dom.get( "learned-card" ) , learned.length > 0 );
	},

	learnedRow( one ) {
		const forget = Dom.el( "button" , { class: "btn btn-sm btn-outline-secondary flex-shrink-0" , text: I18n.get( "reader.learned_forget" ) , attrs: { type: "button" , "aria-label": `${I18n.get( "reader.learned_forget" )} ${one.site}` } } );
		Dom.onPress( forget , async () => {
			await Api.post( "/api/sites/reset" , { site: one.site , learned_only: true } );
			await this.learned();
		} );
		const scores = one.scores.map( ( score ) => Dom.el( "li" , { text: I18n.get( "reader.learned_score" )
			.replace( "{method}" , score.method )
			.replace( "{percent}" , score.percent )
			.replace( "{seconds}" , ( score.ms / 1000 ).toFixed( 1 ) )
			.replace( "{worked}" , score.worked )
			.replace( "{failed}" , score.failed ) } ) );
		return Dom.el( "li" , { class: "list-group-item bg-transparent px-0" , children: [
			Dom.el( "div" , { class: "d-flex justify-content-between align-items-start gap-2" , children: [
				Dom.el( "div" , { children: [
					Dom.el( "div" , { class: "text-break" , text: one.site } ),
					Dom.el( "div" , { class: "small text-body-secondary" , text: `${I18n.get( "reader.learned_first" ).replace( "{method}" , one.method )} · ${Dom.ago( new Date( one.at ) )}` } ),
				] } ),
				forget,
			] } ),
			Dom.el( "ul" , { class: "small text-body-secondary list-unstyled mb-0 mt-1" , children: scores } ),
		] } );
	},

	async search( event ) {
		event.preventDefault();
		const found = await Api.request( `/api/search?${new URLSearchParams( { words: Dom.get( "search-words" ).value.trim() } )}` );
		const list = Dom.get( "search-results" ) , warnings = Dom.get( "search-warnings" );
		Dom.clear( list );
		Dom.clear( warnings );
		found.results.forEach( ( one ) => {
			const title = Dom.el( "button" , { class: "btn btn-link p-0 text-start text-wrap text-break" , text: one.title || one.url , attrs: { type: "button" } } );
			Dom.onPress( title , async () => {
				Dom.get( "reader-url" ).value = one.url;
				await this.open();
				Dom.reveal( Dom.get( "reader-result" ) , "start" );
			} );
			list.append( Dom.el( "li" , { class: "list-group-item px-0" , children: [
				title,
				Dom.el( "div" , { class: "small text-body-secondary text-break" , text: one.url } ),
				Dom.el( "div" , { class: "small text-break" , text: one.snippet } ),
			] } ) );
		} );
		[ ...found.answers , ...found.warnings ].forEach( ( text ) => warnings.append( Dom.el( "li" , { text } ) ) );
		Dom.show( warnings , warnings.childElementCount > 0 );
		Dom.show( list , found.results.length > 0 );
		Dom.show( Dom.get( "search-empty" ) , found.results.length === 0 );
	},

	query( path , values ) {
		return `/api/pages/${path}?${new URLSearchParams( values )}`;
	},

	async open() {
		const values = { url: Dom.get( "reader-url" ).value.trim() };
		if ( Dom.get( "reader-whole" ).checked ) values.whole_page = "true";
		if ( Dom.get( "reader-refresh" ).checked ) values.refresh = "true";
		this.method = Dom.get( "reader-method" ).value;
		if ( this.method ) values.method = this.method;
		const page = await this.wait( values );
		this.url = values.url;
		Dom.clear( Dom.get( "reader-text" ) );
		Dom.text( Dom.get( "reader-title" ) , page.title );
		const link = Dom.get( "reader-link" );
		link.setAttribute( "href" , page.url );
		Dom.text( link , page.url );
		this.outline( page.outline );
		this.add( page );
		Dom.show( Dom.get( "reader-result" ) , true );
		this.learned().catch( () => {} );
	},

	// A difficult site takes minutes; the server says it is still reading.
	async wait( values ) {
		for ( ;; ) {
			try {
				return await Api.request( this.query( "open" , values ) );
			} catch ( error ) {
				if ( error.code !== "still_reading" ) throw error;
				delete values.refresh;
			}
		}
	},

	async more() {
		const values = { url: this.url , cursor: this.cursor };
		if ( this.method ) values.method = this.method;
		this.add( await Api.request( this.query( "more" , values ) ) );
	},

	add( page ) {
		this.cursor = page.next_cursor;
		const facts = I18n.get( "reader.facts" )
			.replace( "{part}" , page.part )
			.replace( "{parts}" , page.parts )
			.replace( "{chars}" , page.total_chars.toLocaleString() )
			.replace( "{method}" , page.method );
		Dom.text( Dom.get( "reader-facts" ) , facts );
		const warnings = Dom.get( "reader-warnings" );
		Dom.clear( warnings );
		const lines = [ ...page.warnings , ...page.tried.map( ( one ) => `${one.method}: ${one.why}` ) ];
		lines.forEach( ( text ) => warnings.append( Dom.el( "li" , { text } ) ) );
		Dom.show( warnings.parentElement , lines.length > 0 );
		Dom.get( "reader-text" ).append( Dom.el( "div" , { class: "reader-part text-break mb-3" , text: page.text } ) );
		Dom.show( Dom.get( "reader-more" ) , page.next_cursor !== null );
	},

	outline( rows ) {
		const list = Dom.get( "reader-outline" );
		Dom.clear( list );
		rows.forEach( ( row ) => list.append( Dom.el( "li" , { text: `${row.number}. ${row.title} (${row.chars.toLocaleString()})` } ) ) );
	},
};
